use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    // Keep the list in sync with the files Vite serves without embedding any bytes.
    println!("cargo:rerun-if-changed=../../photos");
    let mut files: Vec<_> = fs::read_dir("../../photos")?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>()?;
    files.sort_unstable();
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("filenames.txt"), files.join("\n"))
}
