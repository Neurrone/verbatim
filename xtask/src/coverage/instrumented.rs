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

/// `variables`, by which the processes of one program merge their profiles into a
/// few files (`%m` in the name) rather than each write its own (`%p`): under
/// cargo-nextest each test is a process, whose profile is of its whole program,
/// so those of the crates the gate and the unit level on Linux test would fill
/// gigabytes.
pub(super) fn sharing_profiles(mut variables: Variables) -> Result<Variables, String> {
    let file = variables
        .iter_mut()
        .find(|(name, value)| name == "LLVM_PROFILE_FILE" && value.contains("-%p-"));
    let (_, value) =
        file.ok_or("cargo llvm-cov show-env names no profile file for each process")?;
    *value = value.replace("-%p-", "-");
    Ok(variables)
}

/// The environment of the unit level's steps on Windows.
#[cfg(windows)]
pub(super) fn unit_variables() -> Result<Variables, String> {
    instrumented()
}

/// The environment of the unit level's steps on another host: the gate's.
#[cfg(not(windows))]
pub(super) fn unit_variables() -> Result<Variables, String> {
    sharing_profiles(instrumented()?)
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
    fn a_shared_profile_is_named_by_its_program_alone() {
        let of = |file: &str| vec![("LLVM_PROFILE_FILE".to_owned(), file.to_owned())];
        let shared = sharing_profiles(of("/t/verbatim-%p-%4m.profraw"));
        assert_eq!(shared, Ok(of("/t/verbatim-%4m.profraw")));
        assert!(sharing_profiles(of("/t/verbatim.profraw")).is_err());
    }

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
