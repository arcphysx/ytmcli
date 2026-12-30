//! Windows needs no window of ytmcli's own. Edge is always there, and Google trusts
//! a real browser more.

pub fn open(_page: &str) {
    eprintln!("there is no sign-in window for Windows");
    std::process::exit(1);
}
