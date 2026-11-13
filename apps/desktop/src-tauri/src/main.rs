//! Entry point for the desktop app. All logic lives in the library crate.

fn main() {
    if let Err(error) = disrupt_desktop::run() {
        eprintln!("Disrupt failed to start: {error}");
        std::process::exit(1);
    }
}
