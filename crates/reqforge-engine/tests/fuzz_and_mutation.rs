//! Deterministic seeded fuzzing & panic-freedom suite across all ReqForge parsers
//! (Markdown, StrictDoc, reST, Tree-sitter AST across 5 languages, JUnit, TRX,
//! LCOV, Cobertura, bare-metal defmt, Kani, SBY, waivers, external links, and DSSE verify).

use reqforge_ast::extract_annotations;
use reqforge_evidence::{
    cobertura::parse_cobertura, defmt::parse_defmt_log, external_links::parse_external_links,
    junit::parse_junit, kani::parse_kani_log, lcov::parse_lcov, sby::parse_sby_log,
    trx::parse_trx, waivers::parse_waivers,
};
use reqforge_specs::parse_spec_file;

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        let idx = (self.next() as usize) % items.len();
        items[idx]
    }
}

fn synth_corpus(rng: &mut XorShift64, fragments: &[&str], parts: usize) -> String {
    let mut out = String::new();
    for _ in 0..parts {
        out.push_str(rng.pick(fragments));
        out.push('\n');
    }
    out
}

#[test]
fn fuzz_all_spec_and_evidence_parsers_never_panic() {
    let mut rng = XorShift64(0x5245_5146_4F52_4745);
    let fragments = [
        "### r[REQ-001@v1] Title",
        "### r[BAD@] ",
        "<!-- parent: REQ-001 -->",
        "<!-- tags: a, b, , -->",
        "[REQUIREMENT]\nUID: SD-1\nSTATEMENT: >>>\nunclosed",
        ".. req:: Title\n   :id: RST-1\n   :links: A, B",
        "TN:test_foo\nSF:src/lib.rs\nDA:10,1\nDA:bad,bad\nend_of_record",
        "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a \"boom\">]><testsuites><testcase name=\"t\"/></testsuites>",
        "<TestRun><Results><UnitTestResult testName=\"x\" outcome=\"Passed\"/></Results></TestRun>",
        "<coverage><packages><package><classes><class filename=\"a.cs\"><lines><line number=\"1\" hits=\"1\"/></lines></class></classes></package></packages></coverage>",
        "(1/2) running `test_hil`...\n└─ fw::mod @ src/main.rs:42\nERROR panicked at 'boom'\n",
        "[REQFORGE:WITNESS src/drv.rs:12]\n\x1b[32mall tests passed!\x1b[0m",
        "Check 1: harness.assertion.1\n\t - Status: SUCCESS\nVERIFICATION:- SUCCESSFUL",
        "SBY 00:00:01 [bmc] engine_0: property p_ok: PASS",
        "schema_version = 1\n[[waivers]]\nreq_id = \"R-1\"\n",
        "schema_version = 1\n[[links]]\nreq_id = \"R-1\"\nkind = \"impl\"\n",
        "\0\u{0007}\u{FFFD}<<<>>>{{}}[[[]]]\"\"''\\\\",
    ];

    for i in 0..200 {
        let parts = ((rng.next() % 6) + 1) as usize;
        let text = synth_corpus(&mut rng, &fragments, parts);
        let _ = parse_spec_file("fuzz.md", &text);
        let _ = parse_spec_file("fuzz.sdoc", &text);
        let _ = parse_spec_file("fuzz.rst", &text);
        let _ = parse_lcov(&text, "fuzz.lcov", None);
        let _ = parse_cobertura(&text, "fuzz.xml", None);
        let _ = parse_junit(&text, "fuzz.junit.xml");
        let _ = parse_trx(&text, "fuzz.trx");
        let _ = parse_defmt_log(&text, "fuzz.defmt.log", None);
        let _ = parse_kani_log(&text, "fuzz.kani.log");
        let _ = parse_sby_log(&text, "bmc", "fuzz.sby.log");
        let _ = parse_waivers(&text);
        let _ = parse_external_links(&text);

        if i % 20 == 0 {
            let dir = tempfile::tempdir().expect("tempdir");
            let bad_seal = dir.path().join("seal.json");
            std::fs::write(&bad_seal, &text).expect("write bad seal");
            let ver = reqforge_engine::seal::verify_sealed_artifact(&bad_seal, None, false);
            assert!(
                !ver.valid || !ver.errors.is_empty(),
                "random fuzz garbage must never verify as a valid seal"
            );
        }
    }
}

#[test]
fn fuzz_polyglot_tree_sitter_ast_extractors_never_panic() {
    let mut rng = XorShift64(0xA57F_0221_9988_7766);
    let exts = ["rs", "cs", "cpp", "py", "sv"];
    let snippets = [
        "// @req[impl REQ-1@v1]\npub fn f() { assert!(true); }",
        "/// <summary>Hi</summary>\n/// <satisfies id=\"REQ-1@v1\" />\npublic class C { public void M() { Assert.That(1, Is.EqualTo(1)); } }",
        "/* @satisfies REQ-2@v1 */\nint g(int x) { return x + 1; }",
        "# @req[verify REQ-3@v1]\ndef test_x():\n    assert 1 == 1",
        "(* req_impl = \"REQ-4@v1\" *)\nmodule m(input logic clk); always_ff @(posedge clk) begin end endmodule",
        "#[req_impl(\"REQ-5@v1\")]\nfn broken(((( {{{ \"unclosed",
        "[[req::impl(\"REQ-6@v1\")]]\ntemplate<typename T> struct S { /* unclosed",
        "/// <req id=\"\" kind=\"invalid\" />\n",
    ];

    for _ in 0..200 {
        let ext = rng.pick(&exts);
        let parts = ((rng.next() % 5) + 1) as usize;
        let src = synth_corpus(&mut rng, &snippets, parts);
        let path = format!("src/fuzz.{ext}");
        let _ = extract_annotations(&path, &src, &[]);
    }
}
