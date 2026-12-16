fn main() {
    if let Err(err) = noiets::run() {
        eprintln!("Noiets: {err}");
        std::process::exit(1);
    }
}
