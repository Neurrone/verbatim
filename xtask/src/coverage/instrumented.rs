//! The environment a coverage run's cargo commands run in, read from
//! cargo-llvm-cov.

use std::path::PathBuf;
use std::process::Command;

use super::workspace;

/// Environment variables, each a name and its value.
pub(super) type Variables = Vec<(String, String)>;

/// The folder an instrumented build goes to.
pub(super) fn target() -> PathBuf {
    workspace().join("target").join("llvm-cov-target")
}

/// The environment in which any cargo command builds instrumented, and
/// every process started writes its profile, into `target/llvm-cov-target`,
/// apart from `target/debug`: what `cargo llvm-cov show-env` prints for that
/// target folder, and the folder.
pub(super) fn instrumented() -> Result<Variables, String> {
    let target = target();
    let output = Command::new(env!("CARGO"))
        .args(["llvm-cov", "show-env", "--sh"])
        .current_dir(workspace())
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .map_err(|error| format!("could not run cargo llvm-cov show-env: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo llvm-cov show-env failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let printed = String::from_utf8(output.stdout)
        .map_err(|error| format!("cargo llvm-cov show-env printed no UTF-8: {error}"))?;
    let mut variables = exported(&printed)?;
    variables.push(("CARGO_TARGET_DIR".to_owned(), target.display().to_string()));
    Ok(variables)
}

/// The variables of `cargo llvm-cov show-env --sh`'s output, each line an
/// `export NAME=value` for a POSIX shell, which quotes a value in single
/// quotes on any host.
fn exported(printed: &str) -> Result<Variables, String> {
    let line_of = |line: &str| {
        let (name, value) = line.strip_prefix("export ")?.split_once('=')?;
        let value = match value.strip_prefix('\'') {
            Some(quoted) => quoted.strip_suffix('\'')?,
            None => value,
        };
        // A quote inside is quoted by leaving the quotes for it.
        (!value.contains('\'')).then(|| (name.to_owned(), value.to_owned()))
    };
    printed
        .lines()
        .map(|line| {
            line_of(line).ok_or_else(|| format!("cargo llvm-cov show-env printed {line:?}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_printed_environment_is_read_as_its_variables() {
        assert_eq!(
            exported("export A=1\nexport B='C:\\a b\\%p.profraw'\n"),
            Ok(vec![
                ("A".to_owned(), "1".to_owned()),
                ("B".to_owned(), r"C:\a b\%p.profraw".to_owned()),
            ])
        );
        assert!(exported("export A='it'\\''s'").is_err());
        assert!(exported("A=1").is_err());
    }
}
