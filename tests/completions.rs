use norra::interaction::VIEWS;
use std::process::Command;

#[test]
fn completions_work_without_a_terminal() {
    for shell in ["bash", "zsh", "fish"] {
        let output = Command::new(env!("CARGO_BIN_EXE_norra"))
            .args(["completions", shell])
            .output()
            .unwrap();
        assert!(output.status.success(), "{shell}: {:?}", output.stderr);
        assert!(output.stderr.is_empty());
        let script = String::from_utf8(output.stdout).unwrap();
        assert!(!script.contains('\x1b'));
        for name in [
            "theme",
            "norra",
            "nord",
            "ember",
            "view",
            "config",
            "no-gpu",
            "completions",
            "bash",
            "fish",
            "zsh",
        ] {
            assert!(script.contains(name), "{shell} missing {name}");
        }
        for (_, name, _) in VIEWS {
            assert!(
                script.contains(&name.to_ascii_lowercase()),
                "{shell} missing {name}"
            );
        }
    }
}

#[test]
fn invalid_completion_requests_do_not_emit_scripts() {
    for args in [
        &["completions"][..],
        &["completions", "unknown"],
        &["--theme", "nord", "completions", "bash"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_norra"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}
