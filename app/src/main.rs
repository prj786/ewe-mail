//! ewe Mail on libewe (`docs/MAIL-LIBEWE.md`). `--version`, `--status` and
//! `--inbox` print JSON and exit 0; `mailto:…`, `--compose`, `--open
//! <account> <folder> <id>` open the window on that (or hand it to the
//! running one); `--shot=<scene>` is a screenshot scene on the demo's mail
//! (`scripts/shot.sh`), `--demo` the dev mock's mail for UI work.

fn main() -> ewe::iced::Result {
    ewe_mail::trace::mark("main");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(out) = ewe_mail::cli(&args) {
        println!("{out}");
        return Ok(());
    }
    // The software renderer unless the environment chose one: ewe Files
    // measured wgpu at ~250 ms of start-up and ~150 MB of PSS for a window of
    // text and small pictures that tiny-skia draws the same
    // (ewe-apps docs/FILES-LIBEWE.md, "Renderer"). ICED_BACKEND=wgpu turns it on.
    if std::env::var_os("ICED_BACKEND").is_none() {
        // SAFETY: the first thing main does, before any thread exists.
        unsafe { std::env::set_var("ICED_BACKEND", "tiny-skia") };
    }
    ewe::app::run::<ewe_mail::MailApp>()
}
