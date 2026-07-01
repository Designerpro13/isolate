//! Pure conversion-command construction and result classification.
//!
//! All side-effect-free logic for Office→PDF conversion lives here so it can
//! be property-tested independently of process spawning. The actual LibreOffice
//! invocation happens in the viewer IPC layer.

use std::path::{Path, PathBuf};

use thiserror::Error;

/// Errors that can occur during Office→PDF conversion.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum ConversionError {
    #[error("LibreOffice is not available inside the sandbox")]
    LibreOfficeMissing,

    #[error("Conversion timed out")]
    Timeout,

    #[error("Conversion produced no output PDF")]
    EmptyOutput,

    #[error("Failed to spawn LibreOffice: {0}")]
    Spawn(String),
}

/// A fully-resolved plan for invoking LibreOffice headless.
///
/// Built from trusted state only (the viewer's stored file path and a tmpfs
/// directory). No frontend-supplied arguments are accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionPlan {
    /// Resolved libreoffice/soffice path.
    pub program: String,
    /// Arguments: `--headless --convert-to pdf --outdir <out> <input>`.
    pub args: Vec<String>,
    /// Environment variables to set (e.g. `HOME=<profile_dir>`).
    pub env: Vec<(String, String)>,
    /// Expected output path: `<out>/<input_stem>.pdf`.
    pub expected_output: PathBuf,
}

/// Build the conversion plan from trusted state only.
///
/// - `input`: the target file path (from the Viewer's stored state).
/// - `tmp`: a writable Sandbox_Tmpfs directory for output and the LO profile.
/// - `libreoffice`: resolved path to the `libreoffice`/`soffice` binary.
///
/// The plan writes the LibreOffice user profile and output PDF only to `tmp`
/// (Requirements 2.2, 2.3) and constructs the command solely from these trusted
/// inputs (Requirement 2.9).
pub fn build_plan(input: &Path, tmp: &Path, libreoffice: &Path) -> ConversionPlan {
    // Output directory for the converted PDF.
    let outdir = tmp.join("output");

    // LibreOffice user profile directory (HOME is set to this).
    let profile_dir = tmp.join("profile");

    // Derive expected output filename: <input_stem>.pdf
    let input_stem = input
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let expected_output = outdir.join(format!("{}.pdf", input_stem));

    let args = vec![
        "--headless".to_string(),
        "--convert-to".to_string(),
        "pdf".to_string(),
        "--outdir".to_string(),
        outdir.to_string_lossy().to_string(),
        input.to_string_lossy().to_string(),
    ];

    let env = vec![("HOME".to_string(), profile_dir.to_string_lossy().to_string())];

    ConversionPlan {
        program: libreoffice.to_string_lossy().to_string(),
        args,
        env,
        expected_output,
    }
}

/// Classify the outcome of a finished conversion attempt.
///
/// Returns `Ok(expected_output)` on success, or a `ConversionError` describing
/// the failure mode:
/// - `Timeout` when the process was killed for exceeding the wall-clock limit.
/// - `EmptyOutput` when the process exited but produced no output PDF.
///
/// The `expected_output` path must be supplied by the caller (from the plan).
pub fn classify_result(
    exited_ok: bool,
    timed_out: bool,
    output_exists: bool,
) -> Result<(), ConversionError> {
    if timed_out {
        return Err(ConversionError::Timeout);
    }
    if !exited_ok {
        return Err(ConversionError::EmptyOutput);
    }
    if !output_exists {
        return Err(ConversionError::EmptyOutput);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn build_plan_basic() {
        let input = Path::new("/sandbox/files/report.docx");
        let tmp = Path::new("/tmp/isolate-conv");
        let lo = Path::new("/usr/bin/libreoffice");

        let plan = build_plan(input, tmp, lo);

        assert_eq!(plan.program, "/usr/bin/libreoffice");
        assert_eq!(
            plan.args,
            vec![
                "--headless",
                "--convert-to",
                "pdf",
                "--outdir",
                "/tmp/isolate-conv/output",
                "/sandbox/files/report.docx",
            ]
        );
        assert_eq!(
            plan.env,
            vec![("HOME".to_string(), "/tmp/isolate-conv/profile".to_string())]
        );
        assert_eq!(
            plan.expected_output,
            PathBuf::from("/tmp/isolate-conv/output/report.pdf")
        );
    }

    #[test]
    fn build_plan_preserves_stem_with_dots() {
        let input = Path::new("/data/my.report.v2.xlsx");
        let tmp = Path::new("/tmp/conv");
        let lo = Path::new("/usr/bin/soffice");

        let plan = build_plan(input, tmp, lo);

        // file_stem of "my.report.v2.xlsx" is "my.report.v2"
        assert_eq!(
            plan.expected_output,
            PathBuf::from("/tmp/conv/output/my.report.v2.pdf")
        );
    }

    #[test]
    fn build_plan_paths_within_tmp() {
        let input = Path::new("/file.odt");
        let tmp = Path::new("/tmp/work");
        let lo = Path::new("/bin/lo");

        let plan = build_plan(input, tmp, lo);

        // expected_output is within tmp
        assert!(plan.expected_output.starts_with(tmp));
        // HOME env is within tmp
        let home_val = &plan.env[0].1;
        assert!(Path::new(home_val).starts_with(tmp));
    }

    #[test]
    fn classify_result_success() {
        assert_eq!(classify_result(true, false, true), Ok(()));
    }

    #[test]
    fn classify_result_timeout() {
        assert_eq!(
            classify_result(false, true, false),
            Err(ConversionError::Timeout)
        );
        // Timeout takes precedence even if output exists
        assert_eq!(
            classify_result(true, true, true),
            Err(ConversionError::Timeout)
        );
    }

    #[test]
    fn classify_result_empty_output_no_exit_ok() {
        assert_eq!(
            classify_result(false, false, false),
            Err(ConversionError::EmptyOutput)
        );
    }

    #[test]
    fn classify_result_empty_output_exit_ok_but_no_file() {
        assert_eq!(
            classify_result(true, false, false),
            Err(ConversionError::EmptyOutput)
        );
    }
}
