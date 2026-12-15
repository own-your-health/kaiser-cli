# kp — Kaiser Permanente health-plan claims

`kp` downloads your own Kaiser Permanente health-plan claims (Explanation of
Benefit) and coverage through Kaiser's Patient Access API, the CMS
interoperability API Kaiser publishes at
[developer.kp.org](https://developer.kp.org). It runs on your computer and
sends nothing anywhere else ([PRIVACY.md](PRIVACY.md)).

Unofficial; not affiliated with or endorsed by Kaiser Permanente.

It is for any Kaiser Permanente member with a kp.org account, in any
region, who wants their own claims and coverage on their own computer, and
those of the family members they act for on kp.org. Clinical records
(visits, results, notes) at Kaiser come through Epic: use
[`mychart`](https://github.com/own-your-health/mychart-cli) for those.
[docs/api.md](docs/api.md) explains the split.

## Status

v0.3.2: tested against medical-common's mock server and run against
Kaiser's sandbox (synthetic members, a proxy among them;
[docs/api.md](docs/api.md#kaisers-sandbox)). Production access needs
Kaiser's approval of your app, and has not been run yet.

## Install

Pick the target (`aarch64-apple-darwin` for Apple Silicon,
`x86_64-apple-darwin` for an Intel Mac, `x86_64-unknown-linux-gnu`), check
the archive against its `.sha256`, then put `kp` on your PATH:

```sh
t=aarch64-apple-darwin
u=https://github.com/own-your-health/kaiser-cli/releases/latest/download/kp-$t.tar.gz
curl -sSLO "$u" && curl -sSLO "$u.sha256"
shasum -a 256 -c "kp-$t.tar.gz.sha256"    # on Linux: sha256sum -c
tar xzf "kp-$t.tar.gz" && mkdir -p ~/.local/bin && mv kp ~/.local/bin/
kp self-update                            # later releases
```

From source: `make install`.

## Quick start

1. Register an app at developer.kp.org, once:
   [docs/registration.md](docs/registration.md) goes through it step by
   step, and `kp registration` (production) or `kp registration --sandbox`
   prints what to enter. Kaiser's terms keep
   the client id and secret it issues confidential, so each household
   registers its own. The sandbox works right away. Production needs the
   developer account's email on a business or organization domain, and
   waits on Kaiser's review, answered by email.
2. Store the client id and secret it gives you:

   ```sh
   kp auth set-credential --sandbox    # the sandbox's; asks for each without echoing
   kp auth set-credential              # production's, once Kaiser approves
   ```

3. Add a profile for each kp.org account, and sign its member in:

   ```sh
   kp profiles add adult1
   kp auth login --profile adult1 --label adult1
   ```

   Chrome opens Kaiser's sign-in in adult1's own browser profile. Sign in
   with the kp.org user ID and password, pick the member, and approve
   sharing; the window closes when kp has the sign-in. A member who acts
   for family members on kp.org signs in once for each, picking them on
   Kaiser's page, each with a label (`--label child1`). `--org sandbox`
   signs in one of Kaiser's synthetic test members instead.
4. Download the records, or let medrec file them:

   ```sh
   kp records export --profile adult1 --patient adult1 --ndjson    # records-stream/v1 on stdout
   medrec --profile <FOLDER> import --from kp --from-profile adult1 --patient adult1 --person <WHO>
   ```

   [medrec](https://github.com/own-your-health/medrec-cli) v0.2.2 or later runs
   `kp records export` itself. Its own `--profile` names the records folder,
   and `--from-profile` names kp's profile. Later imports leave out
   `--person`: medrec remembers whose they are.

### What needs you

| Step | What you do |
|---|---|
| Registration | The email and phone codes of the developer account; copying each secret, which the portal shows once |
| Production | Wait for Kaiser's approval email |
| Each sign-in | kp.org's user ID and password, any code kp.org sends, the choice of member, and the approval on Kaiser's consent page. kp never fills Kaiser's pages |
| A new kp binary on macOS | One Keychain dialog, on the first run after an install or update: choose Always Allow |

### How long a sign-in lasts

In Kaiser's sandbox the member's consent lasts a year and an access token
an hour. kp renews the token with the refresh token on its own, so exports
need no sign-in until the consent ends, the member removes kp on kp.org
(Profile and Preferences, Data sharing & authorization, Manage access to
health plan information), or Kaiser refuses the renewal. Then the error
names the `kp auth login` command to run. Kaiser's guide does not give
production's lifetimes.

## Use

```sh
kp patients list --profile adult1                         # who is signed in
kp records export --profile adult1 --ndjson --patient adult1   # records-stream/v1 on stdout
kp records export --profile adult1 --ndjson --since 2026-01-01 # only what changed since
kp api --profile adult1 GET 'ExplanationOfBenefit?patient=<id>' # one read, the raw answer
```

Each profile signs in in its own Chrome profile, so one account's kp.org
cookies never sign in another. Every command that uses a sign-in needs
`--profile`; there is no default, and no variable or setting picks one. The
other commands refuse it.

Coming from kp v0.1.x, `kp profiles migrate <NAME> [--org <ORG>] [--patient
<WHO>]` moves the sign-ins it kept, one Keychain item each, into the vault and
the profile, and the client credentials into the vault: no network and no new
approval. The rows not chosen stay for another profile.

`records export` pulls every claim (`ExplanationOfBenefit`), coverage,
encounter and pharmacy dispense Kaiser serves for the member, then the
patient, providers, organizations and locations they name. It writes
medical-common's `records-stream/v1`. A search or reference read Kaiser
refuses or fails, a result a search's answer says it left out, and a
reference that names no valid FHIR id, are listed in the stream's trailer
as skipped; the export stops only when the sign-in, the
network or the output fails. Every sign-in error ends with the `kp` command
that fixes it.

## Commands

| Command | Does |
|---|---|
| `kp orgs list`, `kp orgs search <TEXT>` | the health plan and its sandbox (`org-list/v1`) |
| `kp profiles list\|add\|rename\|remove\|leftovers` | the profiles, one per kp.org account, and what is kept that no profile has (`profile-list/v1`, `profile-change/v1`, `profile-leftovers/v1`, `profile-leftover-removed/v1`); a name is 1 to 32 lowercase letters, digits, `-` or `_`; `remove` takes its sign-ins and its browser profile, and asks first |
| `kp profiles migrate <NAME> [--org <ORG>] [--patient <WHO>]` | kp v0.1.x's sign-ins and client credentials into the vault and the profile |
| `kp registration [--sandbox]` | what to enter at developer.kp.org for production's client, or the sandbox's, on the configured redirect port (`registration/v2`) |
| `kp auth set-credential [--sandbox] [--overwrite]` | store the app's client id and secret (shared by every profile) |
| `kp auth login --profile <NAME> [--org sandbox] [--label <WHO>] [--no-browser] [--timeout <MIN>]` | sign a member in; waits up to `--timeout` minutes (default 10, at most 60) |
| `kp auth status --profile <NAME>` | what is stored (`auth-status/v1`), per environment and member; `clients` has a row per environment: medical-common's `registration` and `configured`, the `environment`, `stored` and `remedy` kp has always given, and `error` for an entry that does not read; a sign-in that does not read has its `error` and `remedy`; `unmigrated` counts what kp v0.1.x left (`kp profiles migrate <NAME>` moves it), or has the `error` and `remedy` of a v0.1.x `state.json` that does not read |
| `kp auth logout --profile <NAME> [--patient <WHO>] [--org <ORG>] [--forget]` | remove the profile's sign-ins; `--forget`, once no other profile holds one, also what they share: the client credentials, kp v0.1.x's Keychain items, and the vault's key |
| `kp auth key [--no-dialog] [--wait <SECONDS>]` | asks the keychain for the vault's key and says what it did (`auth-key/v1`); run it first after an install and answer its dialog with Always Allow |
| `kp auth reset [--force]` | removes every sign-in, the client credentials and the vault's key, for every `--config`, and what kp v0.1.x kept that this config's `state.json` lists; asks first (`auth-reset/v1`, the family's: `entries_removed`, and `sessions_removed`, the same count, deprecated: it goes at the next minor version; `ended_at_provider: false`, since Kaiser is not told; its `remedy` names `kp auth set-credential` and then `kp auth login --profile <NAME>` for each profile of this config that listed members, or one whose settings do not read; when the config does not read, it says who signs in again is not known, and why) |
| `kp patients list --profile <NAME> [--status] [--org <ORG>]` | the profile's members (`patient-list/v1`); `--status` reads each sign-in: `usable`, `refused`, and `error` and `remedy` for one that does not read |
| `kp records export --profile <NAME> --ndjson\|-o <DIR> [--since <DATE>]` | the member's records as `records-stream/v1`; `-o` for the sandbox only |
| `kp api --profile <NAME> GET <PATH>` | one FHIR read as the member |
| `kp config path\|show\|set\|unset` | `redirect_port` (default 7469), `fhir_base` (Kaiser's, or a test server on this machine for the sandbox) |
| `kp self-update`, `kp completions <SHELL>`, `kp info` | the family's standard commands; `info`'s `clients` says whether each environment's client is stored, without the Keychain, with `error` when the vault's directory does not read |

Every command takes `--json`, except `records export --ndjson`, whose
output is already the NDJSON stream.

| Exit code | When |
|---|---|
| 0 | ok |
| 1 | other errors. From the keychain, for every command but `auth key`: the vault's key is lost (`kp auth reset`), or it was not given at a terminal: its dialog was denied there, or the keychain is locked; nothing is lost, so run the command again and allow it. While the dialog is open the command waits |
| 2 | usage, or no client stored (reason `no_client`) |
| 3 | no sign-in is stored, Kaiser ended it, it was removed while the command ran, or what is stored does not read. `error.remedy` has the command. Also the vault's key not given because its dialog went unanswered: a read without a terminal that waited 60 seconds for its dialog (`KP_KEYCHAIN_WAIT` sets another wait in seconds, `0` for none; do not run it again at once, since each run raises another dialog: answer it, or run `kp auth key` once), `profiles leftovers` with `--no-dialog` or `--wait`, and `auth key` whenever it did not get the key (a denied dialog, `--no-dialog` when one is needed, `--wait` ran out) |
| 4 | not found |
| 5 | Kaiser or the network failed, partway through an export too; the keychain is out of reach (`error.reason` is `keychain_unreachable`: the process outlived its login session, or runs with another HOME); or another kp held the lock on the stored sign-ins for too long |
| 6 | a command that asks first (`auth reset`, `profiles remove`, `profiles leftovers --remove`) without a terminal to ask on and without `--force` |

A key that was not given has `error.reason` `key_not_read`, whatever the exit
code: exit 1 at a terminal, exit 3 without one past its wait, and exit 3 from
`auth key` always (cli-common's `auth key` contract, DESIGN.md §1.4). A script
that must tell "allow the keychain's dialog" from "sign in again" reads
`error.reason`.

`records export --ndjson` that fails before its stream begins prints the error
line, then its `--json` error document as the last line of stderr, so medrec
reads why; stdout stays empty. `--ndjson` with `--json` is refused (exit 2),
with its document on stdout as `--json` asks, since no stream begins.

## Profiles

What kp keeps for a profile is its sign-ins, the vault entries `<storage
name>/<organization>/<member>`, and its Chrome profile. The client credentials
are every profile's (`_client/<environment>`).

A storage name is a profile's own and never changes: the name the profile was
added with, or for one added since `profiles rename` came, that name and 16
random hex digits (`storage_name` in the config). So a rename keeps the
sign-ins, and a profile removed and added again, or a config made anew, starts
signed out. `profiles leftovers` lists what is kept that no profile in this
config has, and `--remove <STORAGE_NAME>` deletes one after asking.

`medrec refresh` finds a source's login by the profile's name. After a rename,
bind the source again: `medrec --profile <FOLDER> refresh add --source <ID>
--provider-profile <NEW NAME>`.

### Upgrading to v0.5.0

To v0.5.0 (cli-common v0.57.0, medical-common v0.6.21), nothing to do for
sign-ins or the client credentials. Scripts change where they relied on one of
these:

- `auth-reset/v1` counts what went as `entries_removed`, with
  `ended_at_provider: false`. `sessions_removed`, the same count, is still there
  and deprecated: it goes at the next minor version.
- A command that nobody watches no longer waits for ever for the keychain:
  without a terminal it ends after 60 seconds with exit 3 (`key_not_read`).
  `KP_KEYCHAIN_WAIT` sets another wait in seconds, `0` for none. At a terminal
  nothing changes.
- A missing, unknown or malformed `--profile` has a reason in the JSON error:
  `profile_required`, `profile_unknown`, `profile_invalid`. Exit 2, as before.
- `records export --ndjson` without `--json` that fails before its stream begins
  ends stderr with its error document.

Going back to v0.4.0 needs nothing: the config and the vault are as v0.4.0 left
them.

### Upgrading to v0.4.0

Nothing to do for sign-ins or the client credentials. Scripts change where they
relied on one of these:

- `KP_PROFILE` is not read. Pass `--profile`.
- `profiles add` and `profiles remove` print `profile-change/v1` (they printed
  `profile-add/v1` and `profile-remove/v1`). Adding a configured profile is exit
  2 (it was 0).
- `auth status` and `patients list --status` return the keychain's error, exit
  1 or 5, when the vault's key was not given, is lost or is out of reach. They
  were exit 0, each sign-in with an `error`. A damaged sign-in, or one a newer
  kp stored, is still its own row's `error`.
- `records export` ends incomplete with exit 5 when its token cannot be renewed
  partway for another reason than a refusal (a server error, no connection). It
  skipped what was left and was exit 0.
- A keychain out of reach is exit 5, `keychain_unreachable`; a lost vault key
  is `vault_key_unusable`.
- `profiles migrate` takes `--org` and `--patient`, adds the profile first, and
  its `profile-migrate/v1` has `left`, the rows that stay for another profile.
- `kp --version` adds the commit and the build time after the number; `kp -V`
  prints the number alone.

Going back to v0.3.2 works until a profile is added or renamed. After that v0.3.2
refuses the config (exit 1, "was written by a newer version") and changes
nothing. Before going back, remove each profile added since and rename each
renamed one back, with this release.

## Build

```sh
make install    # cargo install --locked, then signs the binary (macOS)
make verify     # what CI runs
```

## License

Copyright (C) 2026 Caleb Piekstra. Licensed under the GNU Affero General Public License, version 3 only (AGPL-3.0-only); see LICENSE. Releases up to and including v0.3.2 were published under MIT OR Apache-2.0.
