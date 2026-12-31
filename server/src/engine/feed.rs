use super::EngineCmd;
use crate::asr::{AsrEvent, AsrService, AsrStream, BiasContext, StreamOptions};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;
use tokio::sync::mpsc;

/// Bounded frame queue feeding a live ASR session worker. On overflow drops oldest frames
/// and signals the worker to close/restart the ASR session (discontinuity).
pub struct AsrFeed {
    queue: Mutex<VecDeque<(u64, Vec<f32>)>>,
    cap_frames: usize,
    notify: Notify,
    closed: AtomicBool,
    restart: AtomicBool,
}

impl AsrFeed {
    pub fn new(cap_frames: usize) -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(VecDeque::with_capacity(cap_frames.min(256))),
            cap_frames: cap_frames.max(1),
            notify: Notify::new(),
            closed: AtomicBool::new(false),
            restart: AtomicBool::new(false),
        })
    }

    pub fn push(&self, pos: u64, pcm: Vec<f32>) {
        let mut overflow = false;
        if let Ok(mut q) = self.queue.lock() {
            if q.len() >= self.cap_frames {
                q.pop_front();
                overflow = true;
            }
            q.push_back((pos, pcm));
        }
        if overflow {
            self.restart.store(true, Ordering::SeqCst);
        }
        self.notify.notify_one();
    }

    pub fn mark_restart(&self) {
        self.restart.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    fn pop_frame(&self) -> Option<(u64, Vec<f32>)> {
        self.queue.lock().ok().and_then(|mut q| q.pop_front())
    }

    fn take_restart(&self) -> bool {
        self.restart.swap(false, Ordering::SeqCst)
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

pub fn spawn_asr_worker(
    asr: Arc<AsrService>,
    feed: Arc<AsrFeed>,
    canonical_stream_id: String,
    generation: u64,
    opts: StreamOptions,
    cmd_tx: mpsc::Sender<EngineCmd>,
) {
    tokio::spawn(async move {
        run_worker(asr, feed, canonical_stream_id, generation, opts, cmd_tx).await;
    });
}

async fn send_events(
    cmd_tx: &mpsc::Sender<EngineCmd>,
    canonical: &str,
    generation: u64,
    session_base: u64,
    events: Vec<AsrEvent>,
) {
    if events.is_empty() {
        return;
    }
    let _ = cmd_tx
        .send(EngineCmd::AsrEvents {
            canonical_stream_id: canonical.to_string(),
            generation,
            session_base,
            events,
        })
        .await;
}

async fn run_worker(
    asr: Arc<AsrService>,
    feed: Arc<AsrFeed>,
    canonical: String,
    generation: u64,
    opts: StreamOptions,
    cmd_tx: mpsc::Sender<EngineCmd>,
) {
    let mut stream: Option<Box<dyn AsrStream>> = None;
    let mut session_base: u64 = 0;
    let mut pending: Option<(u64, Vec<f32>)> = None;
    let ctx: BiasContext = opts.context.clone();

    loop {
        if stream.is_none() {
            if pending.is_none() {
                let _ = feed.take_restart();
                pending = feed.pop_frame();
                if pending.is_none() {
                    if feed.is_closed() {
                        break;
                    }
                    tokio::select! {
                        _ = feed.notify.notified() => {},
                        _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {},
                    }
                    continue;
                }
            }
            match asr.open_stream(opts.clone()).await {
                Ok(mut s) => {
                    let _ = s.set_context(ctx.clone()).await;
                    let (pos, pcm) = pending.take().unwrap();
                    session_base = pos;
                    match s.push(&pcm).await {
                        Ok(ev) => {
                            send_events(&cmd_tx, &canonical, generation, session_base, ev).await
                        }
                        Err(e) => {
                            tracing::debug!(stream = %canonical, error = %e, "live asr push failed after open");
                            pending = None;
                            continue;
                        }
                    }
                    stream = Some(s);
                }
                Err(e) => {
                    tracing::debug!(stream = %canonical, error = %e, "live asr open failed; retrying");
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    continue;
                }
            }
        }
        // stream is Some
        if feed.take_restart() {
            if let Some(mut s) = stream.take()
                && let Ok(ev) = s.finish().await
            {
                send_events(&cmd_tx, &canonical, generation, session_base, ev).await;
            }
            continue;
        }
        if let Some((pos, pcm)) = feed.pop_frame() {
            if let Some(s) = stream.as_mut() {
                match s.push(&pcm).await {
                    Ok(ev) => send_events(&cmd_tx, &canonical, generation, session_base, ev).await,
                    Err(e) => {
                        tracing::debug!(stream = %canonical, error = %e, "live asr push failed; restarting session");
                        if let Some(mut old) = stream.take()
                            && let Ok(fin) = old.finish().await
                        {
                            send_events(&cmd_tx, &canonical, generation, session_base, fin).await;
                        }
                        // reopen next iteration with next frame as new session base
                        let _ = pos;
                        pending = Some((pos, pcm));
                    }
                }
            }
            continue;
        }
        if feed.is_closed() {
            if let Some(mut s) = stream.take()
                && let Ok(ev) = s.finish().await
            {
                send_events(&cmd_tx, &canonical, generation, session_base, ev).await;
            }
            break;
        }
        // Poll asynchronous events from the live stream (e.g. completion arriving after audio pause).
        if let Some(s) = stream.as_mut() {
            match s.poll_events().await {
                Ok(ev) if !ev.is_empty() => {
                    send_events(&cmd_tx, &canonical, generation, session_base, ev).await;
                }
                Err(e) => {
                    tracing::debug!(stream = %canonical, error = %e, "live asr poll failed; restarting session");
                    if let Some(mut old) = stream.take()
                        && let Ok(fin) = old.finish().await
                    {
                        send_events(&cmd_tx, &canonical, generation, session_base, fin).await;
                    }
                }
                _ => {}
            }
        }
        tokio::select! {
            _ = feed.notify.notified() => {},
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {},
        }
    }
}
