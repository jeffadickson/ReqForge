use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use reqforge_core::{TestCaseResult, TestOutcome};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TrxError {
    #[error("TRX XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),
}

fn attr_val(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.unescape_value().ok())
        .map(|v| v.into_owned())
}

/// Parse Visual Studio / .NET TRX test results (compatible with DocForge NUnit/TRX runs).
// @req[impl RF-EVID-001@v1]
pub fn parse_trx(xml: &str, artifact_path: &str) -> Result<Vec<TestCaseResult>, TrxError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut results = Vec::new();

    loop {
        match reader.read_event()? {
            Event::Start(ref e) | Event::Empty(ref e)
                if e.name().local_name().as_ref() == b"UnitTestResult" =>
            {
                let name = attr_val(e, b"testName").unwrap_or_default();
                let raw_outcome = attr_val(e, b"outcome").unwrap_or_default();
                let outcome = match raw_outcome.as_str() {
                    "Passed" => TestOutcome::Passed,
                    "Failed" => TestOutcome::Failed,
                    "NotExecuted" | "Skipped" => TestOutcome::Skipped,
                    _ => TestOutcome::Error,
                };
                results.push(TestCaseResult {
                    suite: "trx".to_string(),
                    name: name.clone(),
                    full_name: name,
                    outcome,
                    artifact: artifact_path.to_string(),
                    message: None,
                });
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-001@v1]
    #[test]
    fn parses_dotnet_trx_results() {
        let trx = r#"<?xml version="1.0" encoding="utf-8"?>
<TestRun xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
  <Results>
    <UnitTestResult testName="Closure031_A" outcome="Passed" />
    <UnitTestResult testName="Closure031_B" outcome="NotExecuted" />
  </Results>
</TestRun>"#;
        let cases = parse_trx(trx, "results.trx").unwrap();
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].name, "Closure031_A");
        assert_eq!(cases[0].outcome, TestOutcome::Passed);
        assert_eq!(cases[1].outcome, TestOutcome::Skipped);
    }
}
