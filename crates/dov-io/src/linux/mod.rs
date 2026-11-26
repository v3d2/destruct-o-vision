//! Linux multimedia plumbing. Pipelines are owned by I/O workers, never the GPU thread.
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_video as video;

pub(crate) mod camera;
pub(crate) mod movie;
pub(crate) mod writer;

pub(crate) fn init() -> Result<(), String> {
    gst::init().map_err(|e| format!("GStreamer: {e}"))
}

/// Ensures even partially constructed or failed pipelines release their devices and threads.
pub(crate) struct Pipeline(pub gst::Pipeline);
impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

pub(crate) fn error(pipeline: &gst::Pipeline) -> Option<String> {
    let bus = pipeline.bus()?;
    bus.pop_filtered(&[gst::MessageType::Error])
        .and_then(|m| match m.view() {
            gst::MessageView::Error(e) => Some(format!(
                "{}: {} ({:?})",
                e.src().map(|s| s.path_string()).unwrap_or_default(),
                e.error(),
                e.debug()
            )),
            _ => None,
        })
}

pub(crate) fn map_sample(
    sample: &gst::Sample,
) -> Result<video::VideoFrame<video::video_frame::Readable>, String> {
    let caps = sample.caps().ok_or("video sample has no caps")?;
    let info = video::VideoInfo::from_caps(caps).map_err(|e| e.to_string())?;
    if info.format() != video::VideoFormat::Bgra {
        return Err(format!("expected BGRA, received {:?}", info.format()));
    }
    let buffer = sample.buffer_owned().ok_or("video sample has no buffer")?;
    video::VideoFrame::from_buffer_readable(buffer, &info).map_err(|_| "cannot map video buffer".into())
}
