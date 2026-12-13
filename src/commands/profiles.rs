//! `kp profiles`: the logins kp keeps, one per kp.org account. The commands are
//! cli-common's, and `migrate`, which moves what kp v0.1.x kept. A profile's
//! members are in its config settings; its sign-ins in the vault and its
//! browser profile go by its storage name.

use std::cell::Cell;

use pk_cli_auth::profile::{remove_vault_leftover, remove_with_browser, vault_leftovers};
use pk_cli_auth::vault::{KeyState, Migration};
use pk_cli_config::profile::command::{
    check_new_name, run_without_adopt, update_in, Change, DropEntry, ProfileHost,
};
use pk_cli_config::profile::leftovers::{Leftover, Leftovers, LeftoversArgs};
use pk_cli_config::profile::{ProfileName, Profiles, StoredProfile};
use pk_cli_core::{output, CliError};
use pk_med_smart::{migrate_sessions, SessionStore};
use serde_json::{json, Value};

use super::{lost_key, sweep, Ctx, BIN};
use crate::cli::ProfilesCmd;
use crate::config::{Config, ProfileSettings};
use crate::credentials::{client_entry, legacy_client_account};
use crate::kaiser::{self, Environment};
use crate::session::Context;

pub fn run(ctx: &Ctx, cmd: &ProfilesCmd) -> Result<(), CliError> {
    match cmd {
        ProfilesCmd::Shared(cmd) => run_without_adopt(cmd, &Host(ctx), &ctx.common),
        ProfilesCmd::Migrate { name, org, patient } => migrate(ctx, name, org.as_deref(), patient),
    }
}

/// What cli-common's `profiles` commands ask of kp.
pub struct Host<'a>(pub &'a Ctx);

impl ProfileHost for Host<'_> {
    type Help = crate::cli::Help;
    fn bin(&self) -> &str {
        BIN
    }
    fn load(&self) -> Result<Profiles, CliError> {
        self.0.configured()
    }
    fn save(&self, profiles: &Profiles) -> Result<(), CliError> {
        self.update(&mut |now| {
            *now = profiles.clone();
            Ok(())
        })
    }
    fn update(&self, change: Change<'_>) -> Result<(), CliError> {
        update_in(&self.0.store, |c: &mut Config| &mut c.profiles, change)
    }

    /// Whatever can refuse does so first, with everything in place: a move that
    /// has to be finished, the keychain, and a Chrome open on the browser
    /// profile. The sign-ins its settings list go by their names, which needs no
    /// key, and any other of the profile when the key is at hand without a
    /// dialog. Settings that do not read name no sign-in: then the key is needed.
    /// The client credentials are every profile's and stay.
    fn remove_data(&self, gone: &StoredProfile, drop_entry: DropEntry<'_>) -> Result<(), CliError> {
        let ctx = self.0;
        if ctx.current(gone).is_ok() {
            let state = ctx.state_file()?.load()?;
            if let Some(row) = half_moved(ctx, gone, &state.contexts)? {
                return Err(finish_move_first(gone.name(), &row));
            }
        }
        let check = || match ctx.current(gone) {
            Ok(_) => ctx.vault.reachable(),
            Err(_) => read_key(ctx),
        };
        let swept = Cell::new(true);
        let delete = || match ctx.current(gone) {
            // Another removal took the profile, and its sign-ins with it.
            Ok(None) => Ok(()),
            Ok(Some((_, s))) => {
                let sessions = ctx.sessions(gone);
                for c in &s.grants {
                    sessions.delete(&c.account())?;
                }
                swept.set(sweep(&ctx.vault, gone)?);
                Ok(())
            }
            Err(_) => ctx.vault.remove_owned(gone).map(drop).map_err(lost_key),
        };
        remove_with_browser(
            &ctx.lock,
            gone,
            check,
            &ctx.browser_profiles.forget,
            delete,
            drop_entry,
        )?;
        if !swept.get() {
            ctx.note(format!(
                "Only the sign-ins the profile lists were looked for: `{BIN} profiles leftovers` \
                 lists any other kept under `{}`",
                gone.storage()
            ));
        }
        Ok(())
    }

    fn leftovers(&self, args: &LeftoversArgs, found: &mut Leftovers) -> Result<(), CliError> {
        vault_leftovers(&self.0.vault, args, &[], found).map_err(lost_key)?;
        for storage in (self.0.browser_profiles.kept)()? {
            found.browser_profile(storage);
        }
        Ok(())
    }

    /// The steps that can refuse come first, with everything then left in
    /// place: the keychain, then the browser profile (a Chrome open on it).
    fn remove_leftover(&self, left: &Leftover) -> Result<(), CliError> {
        let ctx = self.0;
        if left.entries > 0 {
            read_key(ctx)?;
        }
        (ctx.browser_profiles.forget)(&left.storage_name)?;
        let removed = ctx.lock.forget(|| remove_vault_leftover(&ctx.vault, left));
        removed.map(drop).map_err(lost_key)
    }
}

/// The vault's key, which what is asked next needs: lost or not given, nothing
/// changes.
fn read_key(ctx: &Ctx) -> Result<(), CliError> {
    match ctx.vault.read_key()? {
        KeyState::Lost(e) => Err(lost_key(e)),
        KeyState::NoEntries | KeyState::Read => Ok(()),
    }
}

/// The row of `rows`, which kp v0.1.x left in `state.json`, whose move into
/// `profile` stopped partway: the vault has its sign-in there and the profile's
/// settings do not list it. Reads no key.
fn half_moved(
    ctx: &Ctx,
    profile: &StoredProfile,
    rows: &[Context],
) -> Result<Option<Context>, CliError> {
    let settings = ctx.current(profile)?.map(|(_, s)| s).unwrap_or_default();
    let sessions = ctx.sessions(profile);
    for row in rows {
        let listed = settings.grants.iter().any(|c| c.account() == row.account());
        if !listed && sessions.may_be_stored(&row.account())? {
            return Ok(Some(row.clone()));
        }
    }
    Ok(None)
}

/// The refusal while a move into `profile` is unfinished: the vault may hold the
/// only copy of that sign-in.
fn finish_move_first(profile: &ProfileName, row: &Context) -> CliError {
    CliError::Usage(format!(
        "moving the sign-in of member {} at {} into profile `{profile}` stopped partway, and has \
         to finish first",
        row.display(),
        row.organization
    ))
    .with_remedy(format!(
        "finish it with `{BIN} profiles migrate {profile} --org {} --patient {}`",
        row.organization,
        row.label.as_deref().unwrap_or("<WHO>")
    ))
}

/// The sign-ins kp v0.1.x kept (one Keychain item each, listed in
/// `state.json`) that `--org` and `--patient` choose, into `name`, and the
/// client credentials it kept into the vault's shared `_client/<environment>`
/// entries. No network, no new approval. Each old item a newly built kp reads
/// costs one Keychain dialog, once.
///
/// The order lets it stop anywhere and be run again: the profile is added, then
/// for each sign-in its copy is stored and the old item deleted, the profile's
/// settings list it, and its row leaves `state.json`. Until that last write the
/// same command finds the row and finishes ([`half_moved`]). The rows not chosen
/// stay for another profile's move; the file goes with the last.
/// `profile-migrate/v1`'s payload: `profile`, `added`, `grants`, `sessions` and
/// `clients` (each `moved`, `kept`, `absent`), `left`, `state_cleared`.
fn migrate(ctx: &Ctx, name: &str, org: Option<&str>, patients: &[String]) -> Result<(), CliError> {
    let done = migrated(ctx, name, org, patients)?;
    output::emit(ctx.json(), "profile-migrate", done.clone(), |_| {
        println!(
            "Profile {}: moved {} sign-in(s) and {} client registration(s) into kp's vault; kp \
             v0.1.x no longer finds them.",
            done["profile"].as_str().unwrap_or_default(),
            done["sessions"]["moved"],
            done["clients"]["moved"]
        );
        if done["left"].as_u64().is_some_and(|n| n > 0) {
            println!(
                "{} of kp v0.1.x's sign-ins stay for another profile: `{BIN} profiles migrate \
                 <NAME> --patient <WHO>`",
                done["left"]
            );
        }
    });
    Ok(())
}

fn migrated(
    ctx: &Ctx,
    name: &str,
    org: Option<&str>,
    patients: &[String],
) -> Result<Value, CliError> {
    let name = ProfileName::parse(name)?;
    let host = Host(ctx);
    let profiles = ctx.configured()?;
    check_new_name(&host, &profiles, &name)?;
    let org = org.map(kaiser::resolve_org).transpose()?;
    let state_file = ctx.state_file()?;
    let state = state_file.load()?;
    let wanted = |c: &Context| {
        org.is_none_or(|e| c.organization == e.org_id())
            && (patients.is_empty()
                || patients
                    .iter()
                    .any(|p| c.id == *p || c.label.as_deref() == Some(p.as_str())))
    };
    let chosen: Vec<Context> = state
        .contexts
        .iter()
        .filter(|c| wanted(c))
        .cloned()
        .collect();
    if let Some(p) = patients.iter().find(|p| {
        !chosen
            .iter()
            .any(|c| c.id == **p || c.label.as_deref() == Some(p.as_str()))
    }) {
        return Err(CliError::NotFound(format!(
            "no sign-in kp v0.1.x kept is member `{p}`"
        )));
    }
    for other in profiles.names().filter(|other| **other != name) {
        let other = profiles.stored(other)?;
        if let Some(row) = half_moved(ctx, &other, &chosen)? {
            return Err(finish_move_first(other.name(), &row));
        }
    }
    let pairs: Vec<(String, String)> = Environment::ALL
        .iter()
        .map(|e| (legacy_client_account(*e), client_entry(*e)))
        .collect();
    let pairs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut added = false;
    host.update(&mut |profiles| {
        check_new_name(&host, profiles, &name)?;
        added = profiles.add(name.clone());
        Ok(())
    })?;
    let clients = ctx
        .lock
        .hold(|| ctx.vault.migrate_from(ctx.legacy.as_ref(), &pairs))
        .map_err(lost_key)?;
    let profile = ctx.configured()?.stored(&name)?;
    let sessions = ctx.sessions(&profile);
    let mut done = Migration::default();
    let mut grants = 0;
    for row in &chosen {
        let account = row.account();
        // One account per call, so each sign-in is listed as soon as it moved.
        let one = migrate_sessions(
            ctx.legacy.as_ref(),
            &sessions,
            std::slice::from_ref(&account),
            &ctx.lock,
        )
        .map_err(lost_key)?;
        done.moved += one.moved;
        done.kept += one.kept;
        done.absent += one.absent;
        // Moved, or there already; a row whose sign-in is neither has nothing
        // left to sign in with, and is listed all the same, as v0.4 did.
        grants += 1;
        ctx.update_settings(&profile, |settings: &mut ProfileSettings| {
            let listed = settings.grants.iter().any(|c| c.account() == account);
            if one.moved > 0 || !listed {
                settings.upsert(row.clone());
            }
        })?;
        ctx.lock.hold(|| {
            let mut now = state_file.load()?;
            now.remove_context(&row.organization, &row.id);
            state_file.save(&now)
        })?;
    }
    let mut left = state_file.load()?;
    for e in Environment::ALL {
        left.remove_client(e);
    }
    let state_cleared = if left.contexts.is_empty() {
        state_file.clear()?
    } else {
        state_file.save(&left)?;
        false
    };
    Ok(json!({
        "profile": name.as_str(),
        "added": added,
        "grants": grants,
        "sessions": counts(&done),
        "clients": counts(&clients),
        "left": left.contexts.len(),
        "state_cleared": state_cleared,
    }))
}

fn counts(m: &Migration) -> Value {
    json!({ "moved": m.moved, "kept": m.kept, "absent": m.absent })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::auth::tests::ctx;
    use crate::credentials::ClientCredentials;
    use crate::state::State;
    use pk_cli_auth::vault::KeyStore;
    use pk_cli_config::profile::command::ProfilesWithoutAdopt;
    use pk_cli_secrets::Secret;
    use pk_med_smart::SessionStore;

    fn context(id: &str) -> Context {
        Context {
            id: id.into(),
            organization: Environment::Sandbox.org_id().into(),
            label: Some("adult1".into()),
            relationship: None,
            fhir_user: None,
            signed_in_at: "2020-01-01T00:00:00Z".into(),
        }
    }

    /// A session as kp v0.1.x stored it: one item at its account.
    fn legacy_session(id: &str) -> String {
        json!({
            "format": 1,
            "organization": Environment::Sandbox.org_id(),
            "patient": id,
            "fhir_base": "http://127.0.0.1:9/fhir",
            "issuer": null,
            "token_endpoint": "http://127.0.0.1:9/token",
            "client_id": "client-one",
            "scope": "patient/*.read",
            "tokens": { "access_token": "a", "token_type": "Bearer", "obtained_at": 1 },
        })
        .to_string()
    }

    #[test]
    fn migrate_moves_the_old_items_into_a_new_profile_and_removes_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = ctx(dir.path());
        let legacy = pk_cli_auth::vault::MemoryKeys::new();
        let c = context("pat-0001");
        legacy
            .set(&c.account(), &Secret::new(legacy_session("pat-0001")))
            .unwrap();
        let client =
            serde_json::to_string(&ClientCredentials::new("client-one", "secret-one").unwrap())
                .unwrap();
        legacy
            .set(
                &legacy_client_account(Environment::Sandbox),
                &Secret::new(client),
            )
            .unwrap();
        ctx.legacy = Box::new(legacy);
        let state_file = ctx.state_file().unwrap();
        state_file
            .save(&State {
                clients: vec![Environment::Sandbox],
                contexts: vec![c.clone()],
            })
            .unwrap();

        let done = migrated(&ctx, "adult2", None, &[]).unwrap();
        assert_eq!(
            done,
            json!({
                "profile": "adult2",
                "added": true,
                "grants": 1,
                "sessions": {"moved": 1, "kept": 0, "absent": 0},
                "clients": {"moved": 1, "kept": 0, "absent": 1},
                "left": 0,
                "state_cleared": true,
            })
        );

        let adult2 = ProfileName::parse("adult2").unwrap();
        let config = ctx.config().unwrap();
        assert!(config.profiles.contains(&adult2));
        let settings: ProfileSettings = config.profiles.settings(&adult2).unwrap();
        assert_eq!(settings.grants, vec![c.clone()]);
        let session = ctx
            .sessions(&ctx.stored(&adult2).unwrap())
            .load(&c.account())
            .unwrap()
            .unwrap();
        assert_eq!(session.patient.as_deref(), Some("pat-0001"));
        assert!(ctx.legacy.get(&c.account()).unwrap().is_none());
        assert!(
            crate::credentials::read_client(&ctx.vault, Environment::Sandbox)
                .unwrap()
                .is_some()
        );
        assert!(!state_file.path().exists());
        // Idempotent: a second run finds nothing to move and changes nothing.
        migrate(&ctx, "adult2", None, &[]).unwrap();
        assert!(ctx
            .sessions(&ctx.stored(&adult2).unwrap())
            .load(&c.account())
            .unwrap()
            .is_some());
    }

    fn shared(ctx: &Ctx, cmd: ProfilesWithoutAdopt) -> Result<(), CliError> {
        run(ctx, &ProfilesCmd::Shared(cmd))
    }

    fn remove(ctx: &Ctx, name: &str, force: bool) -> Result<(), CliError> {
        let name = name.into();
        shared(ctx, ProfilesWithoutAdopt::Remove { name, force })
    }

    #[test]
    fn remove_takes_the_sign_ins_and_the_config_and_leaves_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        shared(
            &ctx,
            ProfilesWithoutAdopt::Add {
                name: "adult2".into(),
            },
        )
        .unwrap();
        let adult1 = ProfileName::parse("adult1").unwrap();
        let adult2 = ProfileName::parse("adult2").unwrap();
        let session = pk_med_smart::decode_session(&legacy_session("pat-0001")).unwrap();
        let c = context("pat-0001");
        for p in [&adult1, &adult2] {
            ctx.sessions(&ctx.stored(p).unwrap())
                .save(&session)
                .unwrap();
            let mut s = ProfileSettings::default();
            s.upsert(c.clone());
            ctx.save_settings(p, &s).unwrap();
        }
        let one = ctx.stored(&adult1).unwrap();
        remove(&ctx, "adult1", true).unwrap();
        let config = ctx.config().unwrap();
        assert!(!config.profiles.contains(&adult1));
        assert!(config.profiles.contains(&adult2));
        assert!(ctx.sessions(&one).accounts().unwrap().is_empty());
        let two = ctx.stored(&adult2).unwrap();
        assert_eq!(ctx.sessions(&two).accounts().unwrap().len(), 1);
        assert_eq!(remove(&ctx, "adult1", true).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn remove_without_force_off_a_terminal_asks_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = ctx(dir.path());
        // `--json` never asks, whatever stdin is.
        ctx.common.json = true;
        assert_eq!(remove(&ctx, "adult1", false).unwrap_err().exit_code(), 6);
        assert!(ctx
            .config()
            .unwrap()
            .profiles
            .contains(&ProfileName::parse("adult1").unwrap()));
    }

    #[test]
    fn adding_a_profile_that_is_there_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        let add = |name: &str| shared(&ctx, ProfilesWithoutAdopt::Add { name: name.into() });
        add("adult2").unwrap();
        assert_eq!(add("adult2").unwrap_err().exit_code(), 2);
    }

    /// A Keychain that refuses every read, as one whose dialog was denied.
    struct Refusing;

    impl KeyStore for Refusing {
        fn get(&self, _: &str) -> Result<Option<Secret>, CliError> {
            Err(CliError::Other("the Keychain refused".into()))
        }
        fn set(&self, _: &str, _: &Secret) -> Result<(), CliError> {
            Err(CliError::Other("the Keychain refused".into()))
        }
        fn delete(&self, _: &str) -> Result<bool, CliError> {
            Err(CliError::Other("the Keychain refused".into()))
        }
    }

    #[test]
    fn a_migrate_that_cannot_read_the_old_items_moves_nothing_and_keeps_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = ctx(dir.path());
        ctx.legacy = Box::new(Refusing);
        let state_file = ctx.state_file().unwrap();
        state_file
            .save(&State {
                clients: vec![Environment::Sandbox],
                contexts: vec![context("pat-0001")],
            })
            .unwrap();
        assert!(migrated(&ctx, "adult2", None, &[]).is_err());
        // The profile is added first, so that the move can be run again into it.
        let adult2 = ctx.stored(&ProfileName::parse("adult2").unwrap()).unwrap();
        assert!(ctx.sessions(&adult2).accounts().unwrap().is_empty());
        assert!(state_file.path().exists());
    }

    #[test]
    fn a_remove_whose_browser_profile_stays_keeps_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = ctx(dir.path());
        ctx.browser_profiles.forget =
            Box::new(|_| Err(CliError::Other("Chrome holds the profile".into())));
        assert!(remove(&ctx, "adult1", true).is_err());
        assert!(ctx
            .config()
            .unwrap()
            .profiles
            .contains(&ProfileName::parse("adult1").unwrap()));
    }

    /// A move that stopped after the sign-in went into the profile's vault entry
    /// and its old item was deleted: the entry is the only copy, and the profile
    /// does not list it. Its removal, and a move of the same row into another
    /// profile, change nothing; the same command again finishes.
    #[test]
    fn a_move_that_stopped_partway_is_finished_before_anything_else() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        let c = context("pat-0001");
        let state_file = ctx.state_file().unwrap();
        state_file
            .save(&State {
                clients: vec![],
                contexts: vec![c.clone()],
            })
            .unwrap();
        let adult1 = ctx.stored(&ProfileName::parse("adult1").unwrap()).unwrap();
        let session = pk_med_smart::decode_session(&legacy_session("pat-0001")).unwrap();
        ctx.sessions(&adult1).save(&session).unwrap();
        let before = std::fs::read(ctx.store.path().unwrap()).unwrap();
        let e = remove(&ctx, "adult1", true).unwrap_err();
        assert_eq!(e.exit_code(), 2, "{e}");
        let e = migrated(&ctx, "adult2", None, &[]).unwrap_err();
        assert_eq!(e.exit_code(), 2, "{e}");
        assert!(
            e.remedy().unwrap().contains("profiles migrate adult1"),
            "{e}"
        );
        assert_eq!(std::fs::read(ctx.store.path().unwrap()).unwrap(), before);
        assert!(state_file.path().exists());
        migrated(&ctx, "adult1", None, &[]).unwrap();
        let settings: ProfileSettings = ctx
            .config()
            .unwrap()
            .profiles
            .settings(adult1.name())
            .unwrap();
        assert_eq!(settings.grants, vec![c]);
        assert!(!state_file.path().exists());
        assert_eq!(ctx.sessions(&adult1).accounts().unwrap().len(), 1);
    }

    #[test]
    fn a_profile_name_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        for bad in ["", "Adult1", "_client", "has space", "a/b"] {
            let name = bad.into();
            let e = shared(&ctx, ProfilesWithoutAdopt::Add { name }).unwrap_err();
            assert_eq!(e.exit_code(), 2, "{bad}");
        }
    }
}
