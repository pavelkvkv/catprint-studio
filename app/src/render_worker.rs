//! Background render worker: debounced, generation-tagged, never blocks the UI.

use std::thread;

use cprint_doc::Document;
use cprint_render::{RenderOutput, RenderParams, Renderer};
use crossbeam_channel::{unbounded, Receiver, Sender};

pub struct RenderRequest {
    pub generation: u64,
    /// Identifies the open document; a change invalidates the decoded-asset cache.
    pub doc_epoch: u64,
    pub doc: Document,
    pub params: RenderParams,
}

pub struct RenderResponse {
    pub generation: u64,
    /// Geometry of the request that produced this result, so preview
    /// post-processing never mixes a cached raster with newer settings.
    pub geometry: (u32, u32, u32),
    pub result: Result<RenderOutput, String>,
}

pub struct RenderWorker {
    tx: Sender<RenderRequest>,
    rx: Receiver<RenderResponse>,
}

impl RenderWorker {
    pub fn spawn() -> Self {
        let (tx, req_rx) = unbounded::<RenderRequest>();
        let (resp_tx, rx) = unbounded::<RenderResponse>();

        thread::Builder::new()
            .name("cprint-render".into())
            .spawn(move || {
                let mut renderer = Renderer::new();
                let mut last_epoch = u64::MAX;
                while let Ok(mut req) = req_rx.recv() {
                    // Keep only the freshest request while the previous render ran.
                    while let Ok(newer) = req_rx.try_recv() {
                        req = newer;
                    }
                    if req.doc_epoch != last_epoch {
                        renderer.clear_assets();
                        last_epoch = req.doc_epoch;
                    }
                    let result = renderer
                        .render(&req.doc, &req.params)
                        .map_err(|e| e.to_string());
                    if resp_tx
                        .send(RenderResponse {
                            generation: req.generation,
                            geometry: (
                                req.params.head_width_dots,
                                req.params.paper_offset_dots,
                                req.params.paper_width_dots,
                            ),
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("spawn render worker");

        Self { tx, rx }
    }

    pub fn request(&self, request: RenderRequest) {
        let _ = self.tx.send(request);
    }

    pub fn try_recv(&self) -> Option<RenderResponse> {
        self.rx.try_recv().ok()
    }
}
