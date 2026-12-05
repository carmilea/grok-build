pub(super) struct ArtLayer {
    pub width: usize,
    pub height: usize,
    pub runs: &'static [ArtRun],
}

pub(super) struct ArtRun {
    pub x: usize,
    pub y: usize,
    pub len: usize,
    pub tone: u8,
}

include!(concat!(env!("OUT_DIR"), "/splash_art.rs"));

pub(super) const LAYERS: [&ArtLayer; 3] = [&BODY, &SAILS, &CROWN];
