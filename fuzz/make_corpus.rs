//! ファジングの出発点にする、正しいデータを書き出す。

use libakaza::broken_data::TARGETS;

fn main() -> std::io::Result<()> {
    for target in TARGETS {
        let dir = format!("{}/corpus/{}", env!("CARGO_MANIFEST_DIR"), target.name);
        std::fs::create_dir_all(&dir)?;
        for (i, sample) in (target.samples)().iter().enumerate() {
            std::fs::write(format!("{dir}/sample-{i}"), sample)?;
        }
    }
    Ok(())
}
