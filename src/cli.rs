//! The command tree.

use clap::{Args, Parser, Subcommand};
use clap_complete::Shell;
use pk_cli_config::profile::command::ProfilesWithoutAdopt;
use pk_cli_config::profile::{FlagHelp, ProfileFlag};
use pk_cli_core::CommonArgs;
use pk_cli_secrets::SecretSourceArgs;
use pk_cli_selfupdate::SelfUpdateArgs;

/// What `--profile`'s help says.
pub struct Help;

impl FlagHelp for Help {
    const ABOUT: &'static str =
        "The login to use, one per kp.org account. Every command that uses a sign-in (auth login, \
         auth status, auth logout, patients, records, api) requires it; the others refuse it. \
         There is no default.";
    const SIGN_IN: &'static str = "auth login --profile <NAME> --label <WHO>";
}

/// Pull your own Kaiser Permanente health-plan claims (Explanation of
/// Benefit) and coverage through Kaiser's Patient Access API. Unofficial; not
/// affiliated with or endorsed by Kaiser Permanente.
#[derive(Parser, Debug)]
#[command(name = "kp", version, long_version = pk_cli_core::version!(), about, long_about = None)]
pub struct Cli {
    #[command(flatten)]
    pub common: CommonArgs,

    /// Config file location (default ~/.config/kp/config.json).
    #[arg(long, global = true, value_name = "PATH", env = "KP_CONFIG")]
    pub config: Option<std::path::PathBuf>,

    #[command(flatten)]
    pub profile: ProfileFlag<Help>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// The organizations kp reaches: Kaiser Permanente's health plan, and its
    /// sandbox (org-list/v1).
    #[command(subcommand)]
    Orgs(OrgsCmd),
    /// The logins kp keeps, one per kp.org account: list, add, rename and
    /// remove them, list what no profile has, and move what kp v0.1 kept
    /// into one (profile-list/v1, profile-change/v1, profile-leftovers/v1,
    /// profile-migrate/v1).
    #[command(subcommand)]
    Profiles(ProfilesCmd),
    /// The app's client registration with Kaiser, signing in as a member,
    /// and the stored sign-ins.
    #[command(subcommand)]
    Auth(AuthCmd),
    /// The members signed in (patient-list/v1).
    #[command(subcommand)]
    Patients(PatientsCmd),
    /// A member's claims and coverage as a records-stream/v1 NDJSON stream.
    #[command(subcommand)]
    Records(RecordsCmd),
    /// One FHIR read as the signed-in member: `kp api GET
    /// ExplanationOfBenefit?patient=<id>`.
    Api(ApiArgs),
    /// Non-secret settings: the redirect port, a test server's FHIR base.
    #[command(subcommand)]
    Config(ConfigCmd),
    /// What to enter in Kaiser's developer portal to register an app for
    /// kp, and how to store the client id and secret it issues: production's
    /// client, or with --sandbox the sandbox's (registration/v2;
    /// docs/registration.md walks through it).
    Registration(RegistrationArgs),
    /// Update to the latest release from GitHub.
    SelfUpdate(SelfUpdateArgs),
    /// Print a shell completion script.
    Completions { shell: Shell },
    /// Machine-readable capability discovery (cli-info/v1).
    Info,
}

impl Command {
    /// The command's name, when it does not run as a profile and refuses
    /// `--profile`.
    pub fn without_profile(&self) -> Option<&'static str> {
        match self {
            Command::Auth(AuthCmd::SetCredential(_)) => Some("auth set-credential"),
            Command::Auth(AuthCmd::Key(_)) => Some("auth key"),
            Command::Auth(AuthCmd::Reset { .. }) => Some("auth reset"),
            Command::Auth(_) | Command::Patients(_) | Command::Records(_) | Command::Api(_) => None,
            Command::Orgs(_) => Some("orgs"),
            Command::Profiles(_) => Some("profiles"),
            Command::Config(_) => Some("config"),
            Command::Registration(_) => Some("registration"),
            Command::SelfUpdate(_) => Some("self-update"),
            Command::Completions { .. } => Some("completions"),
            Command::Info => Some("info"),
        }
    }
}

#[derive(Args, Debug)]
pub struct RegistrationArgs {
    /// The sandbox's client, for Kaiser's synthetic test members: it needs no
    /// approval.
    #[arg(long)]
    pub sandbox: bool,
}

#[derive(Subcommand, Debug)]
pub enum OrgsCmd {
    /// Every organization kp reaches.
    #[command(visible_alias = "ls")]
    List,
    /// The organizations whose name, other names or regions contain every
    /// word of TEXT.
    Search { text: String },
}

#[derive(Subcommand, Debug)]
pub enum ProfilesCmd {
    #[command(flatten)]
    Shared(ProfilesWithoutAdopt),
    /// Move one login's sign-ins that kp v0.1 kept (one Keychain item each,
    /// listed in state.json) into the profile NAME, adding it if it is new,
    /// and the client credentials it kept into kp's vault. Local: no network,
    /// no new approval; a newly built kp asks macOS once per item it reads.
    /// One-way: kp v0.1 no longer finds what moved.
    Migrate {
        name: String,
        /// Only the sign-ins at this organization.
        #[arg(long, value_name = "ORG")]
        org: Option<String>,
        /// Only this member (a label or FHIR id); repeat for several.
        #[arg(long, value_name = "ID")]
        patient: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum AuthCmd {
    /// Store the client id and secret Kaiser's developer portal issued for
    /// your app (`kp registration`, docs/registration.md), in kp's vault,
    /// shared by every profile. On a terminal kp asks for each without
    /// echoing it; with --stdin or --from-env it reads `<id>:<secret>`, or
    /// the id and the secret on two lines. Never on the command line.
    SetCredential(SetCredentialArgs),
    /// Sign in as a member in Chrome, in the profile's own browser profile
    /// (Kaiser's sign-in and consent pages, PKCE, a redirect to this
    /// machine). One sign-in per member; a member who acts for family
    /// members on kp.org signs in once for each, picking them on Kaiser's
    /// page.
    Login(LoginArgs),
    /// What is stored and whether it can be used (auth-status/v1).
    Status,
    /// Remove the profile's stored sign-ins (all, or those --org and
    /// --patient select). With --forget, once no other profile holds a
    /// sign-in, also what every profile shares: the client credentials,
    /// what kp v0.1.x left, and the vault's key.
    Logout(LogoutArgs),
    /// Read the vault's key from the Keychain past every cache and say whether
    /// macOS had to ask (auth-key/v1). The first command to run after an
    /// install, with someone at the screen.
    Key(pk_cli_auth::key::KeyArgs),
    /// Remove every stored sign-in, the client credentials and the vault's key
    /// from the Keychain (auth-reset/v1): the way out when the key is lost.
    /// Every --config shares the one vault, so the sign-ins of the others go
    /// too, and what kp v0.1 kept that this config's state.json lists. Kaiser
    /// is not told. Asks first; without a terminal it needs --force (exit 6).
    Reset {
        /// Do not ask first.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Args, Debug)]
pub struct SetCredentialArgs {
    #[command(flatten)]
    pub source: SecretSourceArgs,
    /// The sandbox registration (Kaiser's synthetic test members) instead of
    /// production.
    #[arg(long)]
    pub sandbox: bool,
    /// Replace a client already stored for this environment.
    #[arg(long)]
    pub overwrite: bool,
}

/// `auth login --timeout`'s default, in minutes.
pub const LOGIN_TIMEOUT: u64 = 10;

#[derive(Args, Debug)]
pub struct LoginArgs {
    /// The organization, an id from `kp orgs list`: `kaiser-health-plan`
    /// (the default), or `kaiser-health-plan-sandbox` (`sandbox` for short)
    /// for Kaiser's synthetic test members.
    #[arg(long, value_name = "ORG", default_value = "kaiser-health-plan")]
    pub org: String,
    /// A name for this member in this household (`adult1`, `child1`), to
    /// pick them with --patient later.
    #[arg(long, value_name = "WHO")]
    pub label: Option<String>,
    /// Print the sign-in URL instead of opening Chrome.
    #[arg(long)]
    pub no_browser: bool,
    /// How long to wait for the sign-in to finish, in minutes.
    #[arg(long, value_name = "MIN", default_value_t = LOGIN_TIMEOUT)]
    pub timeout: u64,
}

#[derive(Args, Debug)]
pub struct LogoutArgs {
    #[command(flatten)]
    pub who: PatientArgs,
    /// Also remove what every profile shares, unless another profile still
    /// holds a sign-in: the client id and secret of both environments, kp
    /// v0.1.x's Keychain items and the state.json listing them, and the
    /// vault's key once no entry is left. The config and its profiles stay.
    #[arg(long)]
    pub forget: bool,
}

#[derive(Subcommand, Debug)]
pub enum PatientsCmd {
    /// The members signed in, and how they were reached (self or proxy).
    #[command(visible_alias = "ls")]
    List {
        /// Also read each stored sign-in to report whether it is usable
        /// (reads kp's vault).
        #[arg(long)]
        status: bool,
        /// Only members at this organization: `kaiser-health-plan` or
        /// `kaiser-health-plan-sandbox` (`sandbox` for short).
        #[arg(long, value_name = "ORG")]
        org: Option<String>,
    },
}

/// Which signed-in member a command reads.
#[derive(Args, Debug, Clone, Default)]
pub struct PatientArgs {
    /// The member: a label from `auth login --label` or the FHIR id from
    /// `patients list`. Needed when more than one member is signed in.
    #[arg(long, value_name = "ID")]
    pub patient: Option<String>,
    /// Only members at this organization: `kaiser-health-plan` or
    /// `kaiser-health-plan-sandbox` (`sandbox` for short).
    #[arg(long, value_name = "ORG")]
    pub org: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum RecordsCmd {
    /// Every claim, coverage, encounter and dispense Kaiser serves for the
    /// member, with the patient, providers, organizations and locations they
    /// name, as records-stream/v1 (what `medrec import --from kp` reads).
    Export(ExportArgs),
}

#[derive(Args, Debug)]
pub struct ExportArgs {
    #[command(flatten)]
    pub who: PatientArgs,
    /// Only resources Kaiser changed on or after this day (YYYY-MM-DD); the
    /// member's own Patient record comes whole.
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub since: Option<String>,
    /// Write the stream to stdout.
    #[arg(long, conflicts_with = "output")]
    pub ndjson: bool,
    /// Write the stream to DIR/records.ndjson instead (the sandbox and test
    /// servers only: real records go straight into medrec).
    #[arg(short, long, value_name = "DIR")]
    pub output: Option<std::path::PathBuf>,
}

#[derive(Args, Debug)]
pub struct ApiArgs {
    /// GET only: kp reads and never writes.
    pub method: String,
    /// A path under the FHIR base (`ExplanationOfBenefit?patient=<id>`,
    /// `Coverage/<id>`), or a URL on that server.
    pub path: String,
    #[command(flatten)]
    pub who: PatientArgs,
}

#[derive(Subcommand, Debug)]
pub enum ConfigCmd {
    /// Print the config file path.
    Path,
    /// Show the effective configuration.
    Show,
    /// Set a key: redirect_port, fhir_base.
    Set { key: String, value: String },
    /// Remove a key.
    Unset { key: String },
}
