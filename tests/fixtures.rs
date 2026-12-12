//! Runs every case in `tests/fixtures`: its `input.csv` must produce exactly
//! its `expected.csv`.

use std::{fs, io, path::Path};

#[test]
fn every_fixture_produces_its_expected_output() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut cases = 0;

    for entry in fs::read_dir(&root)? {
        let case = entry?.path();
        let input = fs::read(case.join("input.csv"))?;
        let expected = fs::read_to_string(case.join("expected.csv"))?;

        let mut output = Vec::new();
        payments_engine::run(input.as_slice(), &mut output, io::sink())?;

        assert_eq!(
            String::from_utf8(output)?,
            expected,
            "case {}",
            case.display()
        );
        cases += 1;
    }

    // A missing or empty folder must not pass silently
    assert!(cases > 0, "no fixtures in {}", root.display());

    Ok(())
}
