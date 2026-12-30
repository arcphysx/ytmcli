//! Puts every theme from the `themes` folder into the program, so that a new one
//! only needs a new file.

use std::{env, fmt::Write, fs, path::Path};

const FOLDER: &str = "../../themes";

fn main() {
    println!("cargo::rerun-if-changed={FOLDER}");
    let files = fs::read_dir(FOLDER).expect("the themes are there").map(|file| file.expect("a readable folder").path());
    let mut files: Vec<_> = files.filter(|file| file.extension().is_some_and(|kind| kind == "toml")).collect();
    files.sort();
    let mut list = String::from("[\n");
    for file in files {
        let id = file.file_stem().expect("a file with a name").to_string_lossy();
        let text = fs::read_to_string(&file).expect("a readable theme");
        writeln!(list, "({id:?}, {text:?}),").expect("a string takes everything");
    }
    list.push(']');
    let folder = env::var_os("OUT_DIR").expect("Cargo names a folder");
    fs::write(Path::new(&folder).join("themes.rs"), list).expect("the folder can be written to");
}
