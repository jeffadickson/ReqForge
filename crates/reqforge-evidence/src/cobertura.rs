use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use reqforge_core::{CoverageScope, FileCoverage, portable_path};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoberturaError {
    #[error("Cobertura XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),
}

fn attr_val(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.unescape_value().ok())
        .map(|v| v.into_owned())
}

/// Parse Cobertura XML produced by `coverage.py xml`, `cargo-tarpaulin`, or `coverlet`.
// @req[impl RF-EVID-002@v1]
pub fn parse_cobertura(
    xml: &str,
    artifact_path: &str,
    root_prefix: Option<&str>,
) -> Result<Vec<FileCoverage>, CoberturaError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut by_file: BTreeMap<String, BTreeMap<usize, u64>> = BTreeMap::new();
    let mut current_file: Option<String> = None;

    loop {
        match reader.read_event()? {
            Event::Start(ref e) => match e.name().as_ref() {
                b"class" => {
                    if let Some(filename) = attr_val(e, b"filename") {
                        current_file = Some(normalize_path(&filename, root_prefix));
                    }
                }
                b"line" => {
                    record_line(e, current_file.as_deref(), &mut by_file);
                }
                _ => {}
            },
            Event::Empty(ref e) if e.name().as_ref() == b"line" => {
                record_line(e, current_file.as_deref(), &mut by_file);
            }
            Event::End(ref e) if e.name().as_ref() == b"class" => {
                current_file = None;
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(by_file
        .into_iter()
        .map(|(file, line_hits)| FileCoverage {
            file,
            line_hits,
            scope: CoverageScope::Suite,
            artifact: artifact_path.to_string(),
        })
        .collect())
}

fn record_line(
    e: &BytesStart<'_>,
    current_file: Option<&str>,
    by_file: &mut BTreeMap<String, BTreeMap<usize, u64>>,
) {
    let Some(file) = current_file else {
        return;
    };
    if let (Some(num), Some(hits)) = (attr_val(e, b"number"), attr_val(e, b"hits"))
        && let (Ok(line_no), Ok(count)) = (num.parse::<usize>(), hits.parse::<u64>()) {
            let map = by_file.entry(file.to_string()).or_default();
            *map.entry(line_no).or_insert(0) += count;
        }
}

fn normalize_path(raw: &str, root_prefix: Option<&str>) -> String {
    let p = portable_path(raw);
    if let Some(prefix) = root_prefix {
        let norm = portable_path(prefix);
        let with_slash = if norm.ends_with('/') {
            norm
        } else {
            format!("{norm}/")
        };
        if let Some(stripped) = p.strip_prefix(&with_slash) {
            return stripped.to_string();
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-002@v1]
    #[test]
    fn parses_cobertura_python_coverage() {
        let xml = r#"<?xml version="1.0"?>
<coverage>
  <packages>
    <package name="python">
      <classes>
        <class name="router.py" filename="python/router.py">
          <lines>
            <line number="4" hits="5" />
            <line number="5" hits="3" />
            <line number="6" hits="0" />
          </lines>
        </class>
      </classes>
    </package>
  </packages>
</coverage>"#;
        let records = parse_cobertura(xml, "coverage.xml", None).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].file, "python/router.py");
        assert_eq!(records[0].line_hits.get(&4), Some(&5));
        assert_eq!(records[0].line_hits.get(&6), Some(&0));
    }
}
