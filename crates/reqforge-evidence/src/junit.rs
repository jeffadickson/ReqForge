use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use reqforge_core::{TestCaseResult, TestOutcome};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum JunitError {
    #[error("JUnit XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),
}

fn attr_val(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.unescape_value().ok())
        .map(|v| v.into_owned())
}

/// Parse JUnit XML produced by `cargo-nextest`, `pytest`, `GoogleTest`, `Cocotb`, `VUnit`, `SVUnit`.
// @req[impl RF-EVID-001@v1]
pub fn parse_junit(xml: &str, artifact_path: &str) -> Result<Vec<TestCaseResult>, JunitError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut results = Vec::new();
    let mut current_suite = String::new();
    let mut current_case: Option<TestCaseResult> = None;

    loop {
        match reader.read_event()? {
            Event::Start(ref e) => match e.name().as_ref() {
                b"testsuite" => {
                    if let Some(name) = attr_val(e, b"name") {
                        current_suite = name;
                    }
                }
                b"testcase" => {
                    let classname = attr_val(e, b"classname").unwrap_or_else(|| current_suite.clone());
                    let name = attr_val(e, b"name").unwrap_or_default();
                    let full_name = build_full_name(&classname, &name);
                    current_case = Some(TestCaseResult {
                        suite: classname,
                        name,
                        full_name,
                        outcome: TestOutcome::Passed,
                        artifact: artifact_path.to_string(),
                        message: None,
                    });
                }
                b"failure" => {
                    if let Some(tc) = current_case.as_mut() {
                        tc.outcome = TestOutcome::Failed;
                        tc.message = attr_val(e, b"message");
                    }
                }
                b"error" => {
                    if let Some(tc) = current_case.as_mut() {
                        tc.outcome = TestOutcome::Error;
                        tc.message = attr_val(e, b"message");
                    }
                }
                b"skipped" => {
                    if let Some(tc) = current_case.as_mut() {
                        let typ = attr_val(e, b"type").unwrap_or_default().to_ascii_lowercase();
                        tc.outcome = if typ.contains("xfail") {
                            TestOutcome::XFailed
                        } else {
                            TestOutcome::Skipped
                        };
                        tc.message = attr_val(e, b"message");
                    }
                }
                _ => {}
            },
            Event::Empty(ref e) => match e.name().as_ref() {
                b"testcase" => {
                    let classname = attr_val(e, b"classname").unwrap_or_else(|| current_suite.clone());
                    let name = attr_val(e, b"name").unwrap_or_default();
                    let full_name = build_full_name(&classname, &name);
                    results.push(TestCaseResult {
                        suite: classname,
                        name,
                        full_name,
                        outcome: TestOutcome::Passed,
                        artifact: artifact_path.to_string(),
                        message: None,
                    });
                }
                b"failure" => {
                    if let Some(tc) = current_case.as_mut() {
                        tc.outcome = TestOutcome::Failed;
                        tc.message = attr_val(e, b"message");
                    }
                }
                b"error" => {
                    if let Some(tc) = current_case.as_mut() {
                        tc.outcome = TestOutcome::Error;
                        tc.message = attr_val(e, b"message");
                    }
                }
                b"skipped" => {
                    if let Some(tc) = current_case.as_mut() {
                        let typ = attr_val(e, b"type").unwrap_or_default().to_ascii_lowercase();
                        tc.outcome = if typ.contains("xfail") {
                            TestOutcome::XFailed
                        } else {
                            TestOutcome::Skipped
                        };
                        tc.message = attr_val(e, b"message");
                    }
                }
                _ => {}
            },
            Event::End(ref e) if e.name().as_ref() == b"testcase" => {
                if let Some(tc) = current_case.take() {
                    results.push(tc);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(results)
}

fn build_full_name(classname: &str, name: &str) -> String {
    if classname.is_empty() || name.starts_with(classname) {
        name.to_string()
    } else {
        format!("{classname}.{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-001@v1]
    #[test]
    fn parses_junit_passed_failed_and_skipped() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="demo" tests="3" failures="1" skipped="1">
    <testcase classname="demo::crc" name="test_crc8_valid" time="0.001" />
    <testcase classname="demo::crc" name="test_crc8_skip" time="0.000">
      <skipped message="not ready" />
    </testcase>
    <testcase classname="demo::crc" name="test_crc8_fail" time="0.002">
      <failure message="expected 0x12" />
    </testcase>
  </testsuite>
</testsuites>"#;
        let cases = parse_junit(xml, "junit.xml").unwrap();
        assert_eq!(cases.len(), 3);
        assert_eq!(cases[0].outcome, TestOutcome::Passed);
        assert_eq!(cases[1].outcome, TestOutcome::Skipped);
        assert_eq!(cases[2].outcome, TestOutcome::Failed);
    }
}
