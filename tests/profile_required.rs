//! Every command names its login, and nothing picks one silently
//! (medical-common DESIGN.md §1.1). The tests are pk-med-records'; this is
//! kp's command table.

use clap::CommandFactory;
use pk_med_records::test_util::commands::{Commands, Needs::*};

fn commands() -> Commands {
    Commands::new(
        env!("CARGO_BIN_EXE_kp"),
        kp::cli::Cli::command(),
        // The arguments leave only the command's login missing.
        &[
            (
                "auth set-credential",
                &["--from-env", "KP_TEST_UNSET_VAR"],
                Nothing,
            ),
            ("auth login", &["--org", "sandbox"], Login),
            ("auth status", &[], Login),
            ("auth logout", &[], Login),
            ("auth key", &[], Nothing),
            ("auth reset", &[], Nothing),
            ("patients list", &[], Login),
            ("records export", &["--ndjson"], Records),
            ("api", &["GET", "Patient/x"], Login),
            ("orgs list", &[], Nothing),
            ("orgs search", &["kaiser"], Nothing),
            ("profiles list", &[], Nothing),
            ("profiles add", &["adult9"], Nothing),
            ("profiles rename", &["adult1", "adult9"], Nothing),
            ("profiles remove", &["adult1"], Nothing),
            ("profiles leftovers", &[], Nothing),
            ("profiles migrate", &["adult9"], Nothing),
            ("config path", &[], Nothing),
            ("config show", &[], Nothing),
            ("config set", &["redirect_port", "8123"], Nothing),
            ("config unset", &["redirect_port"], Nothing),
            ("registration", &[], Nothing),
            ("self-update", &["--check"], Nothing),
            ("completions", &["bash"], Nothing),
            ("info", &[], Nothing),
        ],
    )
    // `auth status` of a profile with no member does not open the vault.
    .reads_a_sign_in(&["profiles", "leftovers"])
}

pk_med_records::command_tests!(commands());
