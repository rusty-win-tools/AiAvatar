#[path = r"..\..\..\src\art.rs"]
pub mod art;
#[path = r"..\..\..\src\design.rs"]
pub mod design;
#[path = r"..\..\..\src\ollama.rs"]
pub mod ollama;

pub mod gallery {
    // Only the atomic save helper is needed from the classic shell.
    use super::store as pulse_ui;
    include!(r"..\..\..\src\gallery.rs");
}

pub mod store;
pub mod studio;
