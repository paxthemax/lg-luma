//! `glyph-pack FONT.ttf...` writes FONT.glyphs beside each face and checks it reads back.
use luma_glyph_pack::{Bytes, Font, pack};
use std::path::PathBuf;

fn convert(source: &PathBuf) -> Result<(), String> {
    let packed = pack(&std::fs::read(source).map_err(|error| error.to_string())?)?;
    let output = source.with_extension("glyphs");
    std::fs::write(&output, &packed).map_err(|error| error.to_string())?;
    let font = Font::new(Bytes::Owned(packed))?;
    println!(
        "Packed {} ({} characters)",
        output.display(),
        font.characters().count()
    );
    Ok(())
}

fn main() {
    let sources: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    // Faces are independent, and the two CJK weights take nearly all of the time.
    let failed = std::thread::scope(|scope| {
        let jobs: Vec<_> = sources
            .iter()
            .map(|source| (source, scope.spawn(move || convert(source))))
            .collect();
        jobs.into_iter()
            .filter_map(|(source, job)| Some((source, job.join().unwrap().err()?)))
            .inspect(|(source, error)| eprintln!("{}: {error}", source.display()))
            .count()
    });
    if failed > 0 || sources.is_empty() {
        std::process::exit(1);
    }
}
