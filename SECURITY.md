# Security

## Reporting a vulnerability in kp

Report it privately through GitHub's private vulnerability reporting
(Security, Report a vulnerability) on
https://github.com/own-your-health/kaiser-cli. Do not open a public issue, and do
not include a real record, member number, token or secret in the report.

## A flaw in Kaiser's API

Kaiser's developer terms require a security flaw found in Kaiser's APIs to
be reported to Kaiser (the Kaiser Permanente National Compliance Hotline)
and not disclosed publicly. Report it there, not here. The terms also
forbid security research or testing against Kaiser's APIs without Kaiser's
written approval; kp does neither.

## What kp guarantees

- Credentials (the app's client id and secret, the member's tokens) live
  only in kp's vault: files encrypted with a key that is one item in the OS
  credential store under the service `piekstra.kp`. They are never printed,
  logged, written to a file unencrypted, or taken from the command line.
- kp's own files (the config with each profile's member ids, the vault)
  are owner-only and written whole. The config holds no secret. The first
  storage name written to it leaves a copy of the file as it was beside it,
  `config.json.before-storage-names` (owner-only), for going back to a release
  before.
- A token is sent only to Kaiser's API origin; a URL from outside the
  binary must be `https` (or `http` to this machine for a test server)
  before a credential travels with it.
- Every command that uses a sign-in names its profile, with no default, and
  each profile signs in in its own Chrome profile.
- A keychain dialog that is denied, or a keychain out of reach, stops `auth
  login` before its window opens, with nothing changed. `auth logout` and
  `profiles remove` delete by name and need no key; with the keychain out of
  reach or Chrome open on the profile, `profiles remove` changes nothing. `auth
  reset` removes every sign-in, the client credentials and the vault's key, for
  every `--config`. A command still running with a sign-in that was removed
  stops at its next request. Kaiser is not told of a removal.
- A keychain dialog nobody answers: at a terminal the command waits for it;
  without one, it ends after 60 seconds with exit 3 (`key_not_read`), and
  `KP_KEYCHAIN_WAIT` sets another wait.
- kp reads; it never writes to Kaiser.
- The test suite and `make verify` never read the real Keychain
  (`KP_KEYCHAIN_SERVICE` points them at an empty service, and the vault at
  a directory beside their scratch config).
