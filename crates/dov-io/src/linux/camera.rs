use super::{Pipeline, error, init, map_sample};
use crate::camera::{CameraConfig, CameraStatus, CaptureDevice, Shared};
use gstreamer as gst;
use gstreamer_app as app;
use gstreamer_video::prelude::*;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub(crate) fn devices() -> Vec<CaptureDevice> {
    if init().is_err() {
        return Vec::new();
    }
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some("Video/Source"), None);
    if monitor.start().is_err() {
        return Vec::new();
    }
    let mut devices: Vec<_> = monitor
        .devices()
        .iter()
        .filter_map(|d| {
            let props = d.properties()?;
            let id = props
                .get::<String>("device.path")
                .or_else(|_| props.get::<String>("api.v4l2.path"))
                .ok()?;
            if !id.starts_with("/dev/video") && !id.starts_with("/dev/v4l/") {
                return None;
            }
            Some(CaptureDevice {
                name: d.display_name().to_string(),
                id,
                caps: d.caps().map(|c| c.to_string()).unwrap_or_default(),
            })
        })
        .collect();
    monitor.stop();
    devices.sort_by(|a, b| a.id.cmp(&b.id));
    devices.dedup_by(|a, b| a.id == b.id);
    devices
}

fn open(path: &str, config: CameraConfig) -> Result<(Pipeline, app::AppSink), String> {
    init()?;
    if [config.width, config.height]
        .into_iter()
        .flatten()
        .any(|n| n == 0 || n > i32::MAX as u32)
    {
        return Err("invalid capture dimensions".into());
    }
    let pipeline = Pipeline(gst::Pipeline::new());
    let source = gst::ElementFactory::make("v4l2src")
        .property("device", path)
        .property("do-timestamp", true)
        .build()
        .map_err(|e| e.to_string())?;
    // Keep MJPEG available: many USB capture cards need it for their fastest modes.
    let mut caps = gst::Caps::new_empty();
    for media in ["video/x-raw", "image/jpeg", "video/x-h264", "video/x-h265"] {
        let mut s = gst::Structure::new_empty(media);
        if let Some(w) = config.width {
            s.set("width", w as i32);
        }
        if let Some(h) = config.height {
            s.set("height", h as i32);
        }
        if let Some((n, d)) = config.framerate {
            if n == 0 || d == 0 || n > i32::MAX as u32 || d > i32::MAX as u32 {
                return Err("invalid capture framerate".into());
            }
            s.set("framerate", gst::Fraction::new(n as i32, d as i32));
        }
        caps.get_mut().unwrap().append_structure(s);
    }
    let filter = gst::ElementFactory::make("capsfilter")
        .property("caps", &caps)
        .build()
        .map_err(|e| e.to_string())?;
    let decode = gst::ElementFactory::make("decodebin")
        .build()
        .map_err(|e| e.to_string())?;
    let convert = gst::ElementFactory::make("videoconvert")
        .build()
        .map_err(|e| e.to_string())?;
    let scale = gst::ElementFactory::make("videoscale")
        .build()
        .map_err(|e| e.to_string())?;
    let sink = frame_sink();
    pipeline
        .0
        .add_many([&source, &filter, &decode, &convert, &scale, sink.upcast_ref()])
        .map_err(|e| e.to_string())?;
    gst::Element::link_many([&source, &filter, &decode]).map_err(|e| e.to_string())?;
    gst::Element::link_many([&convert, &scale, sink.upcast_ref()]).map_err(|e| e.to_string())?;
    let weak = convert.downgrade();
    decode.connect_pad_added(move |_, pad| {
        if let Some(convert) = weak.upgrade() {
            let sink = convert.static_pad("sink").unwrap();
            if !sink.is_linked() {
                let _ = pad.link(&sink);
            }
        }
    });
    pipeline
        .0
        .set_state(gst::State::Playing)
        .map_err(|e| e.to_string())?;
    Ok((pipeline, sink))
}

fn frame_sink() -> app::AppSink {
    app::AppSink::builder()
        .caps(
            &gst::Caps::builder("video/x-raw")
                .field("format", "BGRA")
                .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                .build(),
        )
        .max_buffers(1)
        .drop(true)
        .sync(false)
        .enable_last_sample(false)
        .wait_on_eos(false)
        .build()
}

pub(crate) fn run(index: usize, config: CameraConfig, shared: &Arc<Shared>, stop: mpsc::Receiver<()>) {
    // Pin the path once selected so removing another device cannot silently switch inputs.
    let mut selected: Option<CaptureDevice> = None;
    loop {
        if stop.try_recv() != Err(mpsc::TryRecvError::Empty) {
            return;
        }
        if selected.is_none() {
            selected = devices().into_iter().nth(index);
        }
        let result = (|| {
            let device = selected.as_ref().ok_or("no V4L2 capture device found")?;
            // Test actual access, without prompting or elevating privileges.
            crate::access::capture_device(&device.id)?;
            let (pipeline, sink) = open(&device.id, config)?;
            let mut last = Instant::now();
            let mut running = false;
            loop {
                if stop.try_recv() != Err(mpsc::TryRecvError::Empty) {
                    return Ok(());
                }
                if let Some(e) = error(&pipeline.0) {
                    return Err(e);
                }
                if let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_mseconds(50)) {
                    let frame = map_sample(&sample)?;
                    let stride =
                        usize::try_from(frame.plane_stride()[0]).map_err(|_| "negative capture stride")?;
                    shared.publish(
                        frame.width(),
                        frame.height(),
                        stride,
                        frame.plane_data(0).map_err(|e| e.to_string())?,
                    );
                    last = Instant::now();
                    if !running {
                        shared.set_status(CameraStatus::Running {
                            name: device.name.clone(),
                        });
                        running = true;
                    }
                } else if sink.is_eos() || last.elapsed() > Duration::from_secs(5) {
                    return Err("capture stopped delivering frames; retrying".into());
                }
            }
        })();
        match result {
            Ok(()) => return,
            Err(e) => shared.set_status(CameraStatus::Failed(e)),
        }
        if stop.recv_timeout(Duration::from_secs(2)) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_frame_sink_keeps_only_the_newest_picture() {
        init().unwrap();
        let pipeline = Pipeline(gst::Pipeline::new());
        let source = gst::ElementFactory::make("videotestsrc")
            .property("num-buffers", 100i32)
            .build()
            .unwrap();
        let sink = frame_sink();
        sink.set_caps(Some(
            &gst::Caps::builder("video/x-raw")
                .field("format", "BGRA")
                .field("width", 16i32)
                .field("height", 8i32)
                .build(),
        ));
        pipeline.0.add_many([&source, sink.upcast_ref()]).unwrap();
        source.link(&sink).unwrap();
        pipeline.0.set_state(gst::State::Playing).unwrap();
        let message = pipeline
            .0
            .bus()
            .unwrap()
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .expect("synthetic capture finishes");
        assert!(
            matches!(message.view(), gst::MessageView::Eos(_)),
            "{:?}",
            message.view()
        );
        let sample = sink.try_pull_sample(gst::ClockTime::ZERO).unwrap();
        assert_eq!(sample.buffer().unwrap().offset(), 99);
        assert!(sink.try_pull_sample(gst::ClockTime::ZERO).is_none());
        let frame = map_sample(&sample).unwrap();
        let shared = Shared::default();
        shared.publish(
            frame.width(),
            frame.height(),
            frame.plane_stride()[0] as usize,
            frame.plane_data(0).unwrap(),
        );
        // The same mapped frame path is used by the V4L2 worker.
        assert_eq!((frame.width(), frame.height()), (16, 8));
    }
}
