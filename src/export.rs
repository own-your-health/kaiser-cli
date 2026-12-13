//! What `records export` pulls from Kaiser's Patient Access API, in order:
//!
//! 1. the member's `Patient` record;
//! 2. a search by `patient` of each type Kaiser's CapabilityStatement serves
//!    for a member ([`SEARCHES`]), bounded under `--since` by `_lastUpdated`,
//!    which the CapabilityStatement lists for every type and Kaiser's guide
//!    documents for `ExplanationOfBenefit`;
//! 3. a read of each resource those name by reference ([`REFERENCED`]):
//!    Kaiser's guide serves Coverage, Location, Organization, Patient and
//!    Practitioner by the ids an EOB references.
//!
//! A refused or failed search or read is a [`Skip`], and so is what a search's
//! answer says it left out; the export stops only when the sign-in, the
//! network or the output fails.

use std::collections::BTreeSet;
use std::io::Write;

use pk_cli_core::transport::Transport;
use pk_cli_core::{block_on, CliError, Reason};
use pk_med_fhir::{is_id, FhirClient, RawResource, ReferenceTarget};
use pk_med_records::stream::skip;
use pk_med_records::{RecordsWriter, Skip};
use serde_json::Value;

/// The searches by `patient`, in pull order.
pub const SEARCHES: &[&str] = &[
    "ExplanationOfBenefit",
    "Coverage",
    "Encounter",
    "MedicationDispense",
];

/// The types a reference is read as, sorted.
pub const REFERENCED: &[&str] = &[
    "Coverage",
    "Location",
    "Organization",
    "Patient",
    "Practitioner",
];

/// The types a `--since` export reads whole rather than bounded: the
/// member's Patient record, and what the bounded resources reference.
pub fn since_unbounded() -> Vec<String> {
    REFERENCED.iter().map(|t| t.to_string()).collect()
}

/// Whether a failure ends the export rather than skipping one item: the
/// sign-in refused or gone, or the server unreachable.
fn stops(err: &CliError) -> bool {
    matches!(
        err.reason(),
        Some(Reason::CredentialRefused) | Some(Reason::NoCredential)
    ) || err.reason() == Some(pk_med_fhir::UNREACHABLE)
        || (err.exit_code() == 3 && err.reason() != Some(Reason::Forbidden))
}

fn skip_code(err: &CliError) -> &'static str {
    match err.exit_code() {
        3 => skip::FORBIDDEN,
        4 => skip::NOT_FOUND,
        _ => skip::UPSTREAM,
    }
}

/// An error of one item, to record as a skip; as the error, one that ends the
/// export: `stops`, or a token that could not be renewed, whatever the reason
/// (`FhirClient::skippable`), which would be the error of all that is left.
fn skippable<T: Transport>(fhir: &FhirClient<T>, e: CliError) -> Result<CliError, CliError> {
    let e = fhir.skippable(e)?;
    if stops(&e) {
        Err(e)
    } else {
        Ok(e)
    }
}

/// Pull everything for `patient` into `w`.
pub fn run<T: Transport, W: Write>(
    fhir: &FhirClient<T>,
    w: &mut RecordsWriter<W>,
    patient: &str,
    since: Option<&str>,
    note: &dyn Fn(String),
) -> Result<(), CliError> {
    let base = fhir.base().to_string();
    let mut wanted = Wanted::default();
    // What a search's answer said it left out, by type: part of the type's
    // data, not of one search, so one skip per type and line however many
    // searches carried it (medical-common DESIGN §1.4).
    let mut withheld: BTreeSet<(&str, String)> = BTreeSet::new();

    match block_on(fhir.read("Patient", patient)) {
        Ok(r) => {
            w.resource(&r)?;
        }
        Err(e) => {
            let e = skippable(fhir, e)?;
            w.skip(Skip::resource("Patient", "", skip_code(&e), e.message()))
        }
    }

    for &resource_type in SEARCHES {
        let mut params = vec![("patient", patient.to_string())];
        let mut label = resource_type.to_string();
        if let Some(day) = since {
            params.push(("_lastUpdated", format!("ge{day}")));
            label = format!("{resource_type}?_lastUpdated=ge{day}");
        }
        match block_on(fhir.search(resource_type, &params)) {
            Ok(found) => {
                note(format!(
                    "{resource_type}: {} over {} page(s)",
                    found.resources.len(),
                    found.pages
                ));
                for r in found.resources.iter().chain(&found.included) {
                    w.resource(r)?;
                    references(r, &base, &mut wanted);
                }
                for line in found.withheld() {
                    withheld.insert((resource_type, line));
                }
                if found.truncated {
                    w.skip(Skip::search(
                        label,
                        skip::PAGE_CAP,
                        format!("stopped after {} pages", found.pages),
                    ));
                }
            }
            Err(e) => {
                let e = skippable(fhir, e)?;
                let code = if e.exit_code() == 4 {
                    skip::UNSUPPORTED
                } else {
                    skip_code(&e)
                };
                w.skip(Skip::search(label, code, e.message()));
            }
        }
    }

    for (resource_type, line) in &withheld {
        w.skip(Skip::resource(
            *resource_type,
            "",
            skip::FORBIDDEN,
            line.as_str(),
        ));
    }
    for (resource_type, reason) in &wanted.refused {
        w.skip(Skip::resource(
            resource_type.as_str(),
            "",
            skip::INVALID_REFERENCE,
            reason.as_str(),
        ));
    }
    for (resource_type, id) in wanted.reads {
        if w.written(&resource_type, &id) {
            continue;
        }
        match block_on(fhir.read(&resource_type, &id)) {
            Ok(r) => {
                w.resource(&r)?;
            }
            Err(e) => {
                let e = skippable(fhir, e)?;
                w.skip(Skip::resource(
                    resource_type.as_str(),
                    id.as_str(),
                    skip_code(&e),
                    e.message(),
                ))
            }
        }
    }
    Ok(())
}

/// What the pulled resources name on this server, as [`references`] finds it.
#[derive(Debug, Default)]
pub struct Wanted {
    /// `(type, id)` to read.
    pub reads: BTreeSet<(String, String)>,
    /// `(type, reason)` for a reference to a [`REFERENCED`] type on this
    /// server whose id FHIR does not allow: a skip, since no read can ask for
    /// it. The reason names the type and the id's length, never the id.
    pub refused: BTreeSet<(String, String)>,
}

/// Every `reference` in `r` to a [`REFERENCED`] type on this server, relative
/// or absolute under `base`, into `out`. Contained (`#…`), `urn:`,
/// conditional and other servers' references are left alone.
pub fn references(r: &RawResource, base: &str, out: &mut Wanted) {
    let Ok(value) = r.value() else { return };
    let mut stack = vec![&value];
    while let Some(v) = stack.pop() {
        match v {
            Value::Object(map) => {
                for (key, child) in map {
                    if key == "reference" {
                        if let Some(reference) = child.as_str() {
                            reference_into(reference, base, out);
                        }
                    } else {
                        stack.push(child);
                    }
                }
            }
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
}

fn reference_into(reference: &str, base: &str, out: &mut Wanted) {
    match ReferenceTarget::read(reference) {
        Ok(Some(t)) if t.is_under(base) && REFERENCED.contains(&t.resource_type) => {
            out.reads
                .insert((t.resource_type.to_string(), t.id.to_string()));
        }
        Ok(_) => {}
        Err(refused) if refused.is_under(base) && REFERENCED.contains(&refused.resource_type) => {
            if is_id(refused.id) {
                // Only the `_history` version is refused; kp reads the
                // current version of every reference anyway.
                out.reads
                    .insert((refused.resource_type.to_string(), refused.id.to_string()));
            } else {
                out.refused
                    .insert((refused.resource_type.to_string(), refused.to_string()));
            }
        }
        Err(_) => {}
    }
}

/// The one read a single reference asks for, if any (for the tests).
#[cfg(test)]
fn parse_reference(reference: &str, base: &str) -> Option<(String, String)> {
    let mut out = Wanted::default();
    reference_into(reference, base, &mut out);
    out.reads.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://fhir.example.org/r4";

    #[test]
    fn references_are_relative_or_on_this_base() {
        let r = RawResource::parse(
            r##"{"resourceType":"ExplanationOfBenefit","id":"eob-0001",
            "patient":{"reference":"Patient/pat-0001"},
            "insurer":{"reference":"#payer"},
            "provider":{"reference":"https://fhir.example.org/r4/Practitioner/prac-0001"},
            "facility":{"reference":"https://elsewhere.example.org/r4/Location/loc-9"},
            "careTeam":[{"provider":{"reference":"Organization/org-0001/_history/2"}}],
            "insurance":[{"coverage":{"reference":"Coverage/cov-0001"}}],
            "item":[{"locationReference":{"reference":"Location/loc-0001"}},
                    {"encounter":[{"reference":"Encounter/enc-0001"}]},
                    {"x":{"reference":"Organization/bad id"}}]}"##,
        )
        .unwrap();
        let mut out = Wanted::default();
        references(&r, BASE, &mut out);
        let got: Vec<String> = out.reads.iter().map(|(t, i)| format!("{t}/{i}")).collect();
        assert_eq!(
            got,
            [
                "Coverage/cov-0001",
                "Location/loc-0001",
                "Organization/org-0001",
                "Patient/pat-0001",
                "Practitioner/prac-0001",
            ]
        );
        // `Organization/bad id` is on this server and names no FHIR id.
        let refused: Vec<&str> = out.refused.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(refused, ["Organization"]);
    }

    #[test]
    fn a_refused_reference_is_kept_for_a_skip_only_on_this_server() {
        let r = RawResource::parse(
            r##"{"resourceType":"ExplanationOfBenefit","id":"eob-0002",
            "provider":{"reference":"Practitioner/not an id"},
            "facility":{"reference":"HTTPS://FHIR.EXAMPLE.ORG/r4/Location/also bad"},
            "careTeam":[{"provider":{"reference":"https://elsewhere.example.org/r4/Practitioner/bad one"}}],
            "insurance":[{"coverage":{"reference":"Coverage/cov-0001/_history/not a version"}}],
            "item":[{"encounter":[{"reference":"Encounter/not an id"}]}]}"##,
        )
        .unwrap();
        let mut out = Wanted::default();
        references(&r, BASE, &mut out);
        // A refused version still reads the current Coverage.
        let reads: Vec<String> = out.reads.iter().map(|(t, i)| format!("{t}/{i}")).collect();
        assert_eq!(reads, ["Coverage/cov-0001"]);
        // Another server's reference and an unreferenced type are left alone.
        let refused: Vec<&str> = out.refused.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(refused, ["Location", "Practitioner"]);
        for (_, reason) in &out.refused {
            assert!(
                !reason.contains("bad") && !reason.contains("not an id"),
                "{reason}"
            );
            assert!(reason.contains("characters"), "{reason}");
        }
    }

    #[test]
    fn an_absolute_reference_on_this_base_is_read_in_any_host_case() {
        // The scheme and host compare in any case, on the reference and on the
        // base, and a trailing `/` on the base is ignored. The path keeps its
        // case.
        let lower = "https://fhir.example.org/r4";
        let upper = "HTTPS://FHIR.EXAMPLE.ORG/r4";
        for written in [lower, upper] {
            for base in [lower, upper]
                .map(String::from)
                .into_iter()
                .flat_map(|b| [format!("{b}/"), b])
            {
                assert_eq!(
                    parse_reference(&format!("{written}/Location/loc-0002"), &base),
                    Some(("Location".into(), "loc-0002".into())),
                    "{written} on {base}"
                );
            }
        }
        for other in [
            "https://fhir.example.org/R4/Location/loc-0002",
            "https://fhir.example.org/r4x/Location/loc-0002",
        ] {
            assert_eq!(parse_reference(other, lower), None, "{other}");
        }
    }

    #[test]
    fn a_reference_id_is_read_up_to_pk_med_fhirs_limit() {
        let max = pk_med_fhir::MAX_ID_LEN;
        for (id, read) in [
            ("e".repeat(65), true),
            ("A1b2-C3d4.".repeat(8), true),
            ("x".repeat(max), true),
            ("x".repeat(max + 1), false),
            ("..".to_string(), false),
        ] {
            let got = parse_reference(&format!("Practitioner/{id}"), BASE);
            assert_eq!(got.is_some(), read, "{} characters", id.len());
        }
    }

    #[test]
    fn only_a_refused_sign_in_or_an_unreachable_server_stops() {
        let refused = CliError::Auth("x".into()).because(Reason::CredentialRefused);
        let forbidden = CliError::Auth("x".into()).because(Reason::Forbidden);
        let unreachable = CliError::Upstream("x".into()).because(pk_med_fhir::UNREACHABLE);
        assert!(stops(&refused));
        assert!(stops(&unreachable));
        assert!(!stops(&forbidden));
        assert!(!stops(&CliError::NotFound("x".into())));
        assert!(!stops(&CliError::Upstream("x".into())));
        assert_eq!(skip_code(&forbidden), skip::FORBIDDEN);
    }
}
