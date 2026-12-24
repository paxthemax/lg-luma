use std::{
    collections::{BTreeMap, HashMap},
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

include!("src/catalog_hash.rs");

fn main() -> std::io::Result<()> {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/catalog_hash.rs");
    catalog(&out)?;
    for file in [
        "tile-editor/index.html",
        "tile-editor/app.css",
        "tile-editor/app.js",
        "tile-editor/tiles.js",
        "wallpaper-upload/index.html",
        "wallpaper-upload/app.css",
        "wallpaper-upload/app.js",
        "wallpaper-upload/crop.js",
        "wallpaper-upload/storage.js",
        "web-access/index.html",
        "web-access/web.css",
        "web-access/app.js",
        "web-access/pip.js",
    ] {
        let source = format!("assets/{file}");
        println!("cargo:rerun-if-changed={source}");
        let dest = out.join(format!("{file}.deflate"));
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::write(
            dest,
            miniz_oxide::deflate::compress_to_vec(&fs::read(source)?, 9),
        )?;
    }
    Ok(())
}

/// Lays the translations out as read-only data: one text blob, a packed (offset, length) per
/// key and language, and a hash index over the keys. Nothing is inflated, parsed or allocated
/// at run time, and the kernel pages in (and can drop) only what the current language reads.
/// No pointers are emitted: a position-independent executable would have to relocate them,
/// turning shared file pages into private dirty ones.
fn catalog(out: &Path) -> std::io::Result<()> {
    const SOURCE: &str = "assets/messages.json";
    println!("cargo:rerun-if-changed={SOURCE}");
    let messages: BTreeMap<String, BTreeMap<String, String>> =
        serde_json::from_slice(&fs::read(SOURCE)?).expect("assets/messages.json must be valid");
    let languages: Vec<&str> = messages
        .values()
        .flat_map(|entry| entry.keys().map(String::as_str))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut text = String::new();
    let mut known: HashMap<String, u32> = HashMap::new();
    let mut intern = |value: &str| {
        *known.entry(value.to_owned()).or_insert_with(|| {
            let (offset, length) = (text.len(), value.len());
            assert!(
                offset < 1 << 20 && length < 1 << 12,
                "Catalog span: {value}"
            );
            text.push_str(value);
            (offset as u32) << 12 | length as u32
        })
    };
    let keys: Vec<u32> = messages.keys().map(|key| intern(key)).collect();
    // Group each language's strings, so reading one touches few pages of the others.
    let mut spans = Vec::with_capacity(languages.len() * messages.len());
    for language in &languages {
        for (key, entry) in &messages {
            let value = entry
                .get(*language)
                .or_else(|| entry.get("en"))
                .unwrap_or_else(|| panic!("{key} has no English message"));
            spans.push(intern(value));
        }
    }

    let slots = (messages.len() * 3).next_power_of_two();
    let mut index = vec![u16::MAX; slots];
    for (position, key) in messages.keys().enumerate() {
        let mut slot = catalog_hash(key) as usize & (slots - 1);
        while index[slot] != u16::MAX {
            slot = (slot + 1) & (slots - 1);
        }
        index[slot] = position as u16;
    }

    let mut code = String::new();
    writeln!(
        code,
        "static LANGUAGES: [&str; {}] = {languages:?};",
        languages.len()
    )
    .unwrap();
    writeln!(code, "static KEYS: [u32; {}] = {keys:?};", keys.len()).unwrap();
    writeln!(code, "static SPANS: [u32; {}] = {spans:?};", spans.len()).unwrap();
    writeln!(code, "static INDEX: [u16; {slots}] = {index:?};").unwrap();
    fs::write(out.join("catalog.txt"), &text)?;
    fs::write(out.join("catalog.rs"), code)
}
