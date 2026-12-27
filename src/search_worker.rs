// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Cancellable single-slot background search worker for slow providers
//! (BFS `BQuery`, indexed BFS metadata queries, and external capability plugins)
//! backed by a non-blocking latest-request mailbox so the GPUI UI thread NEVER
//! blocks on `submit()` and the latest active response is never dropped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

const MAX_SEARCH_OUT_CAP: usize = 8;

#[derive(Debug)]
pub struct SearchResponse<Res> {
    pub generation: u64,
    pub payload: Res,
}

struct PendingJob<Req> {
    generation: u64,
    request: Req,
    cancel: Arc<AtomicBool>,
}

struct MailboxState<Req> {
    pending: Option<PendingJob<Req>>,
    shutdown: bool,
}

struct SearchMailbox<Req> {
    state: Mutex<MailboxState<Req>>,
    notify: Condvar,
}

pub struct AsyncSearchWorker<Req: Send + 'static> {
    mailbox: Arc<SearchMailbox<Req>>,
    active_cancel: Option<Arc<AtomicBool>>,
    shutdown: Arc<AtomicBool>,
    generation: u64,
    worker: Option<JoinHandle<()>>,
}

impl<Req: Send + 'static> AsyncSearchWorker<Req> {
    pub fn new<Res, F>(mut executor: F) -> (Self, async_channel::Receiver<SearchResponse<Res>>)
    where
        Res: Send + 'static,
        F: FnMut(Req, &AtomicBool) -> Res + Send + 'static,
    {
        let (out_tx, out_rx) = async_channel::bounded(MAX_SEARCH_OUT_CAP);
        let out_rx_evict = out_rx.clone();
        let mailbox = Arc::new(SearchMailbox {
            state: Mutex::new(MailboxState {
                pending: None,
                shutdown: false,
            }),
            notify: Condvar::new(),
        });
        let mailbox_bg = Arc::clone(&mailbox);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);

        let worker = match thread::Builder::new()
            .name("spotlight-search-worker".to_string())
            .spawn(move || {
                loop {
                    let job = {
                        let mut st = mailbox_bg.state.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if st.shutdown || shutdown_bg.load(Ordering::Acquire) {
                                return;
                            }
                            if let Some(j) = st.pending.take() {
                                break j;
                            }
                            st = mailbox_bg
                                .notify
                                .wait(st)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                    };

                    if job.cancel.load(Ordering::Acquire) || shutdown_bg.load(Ordering::Acquire) {
                        continue;
                    }
                    let payload = executor(job.request, &job.cancel);
                    if !job.cancel.load(Ordering::Acquire) && !shutdown_bg.load(Ordering::Acquire) {
                        let mut msg = SearchResponse {
                            generation: job.generation,
                            payload,
                        };
                        // Non-blocking delivery: evict one stale queued response if full
                        // so the active latest response is never silently dropped (SL-H2).
                        for _ in 0..=MAX_SEARCH_OUT_CAP {
                            match out_tx.try_send(msg) {
                                Ok(()) => break,
                                Err(async_channel::TrySendError::Full(returned)) => {
                                    if job.cancel.load(Ordering::Acquire)
                                        || shutdown_bg.load(Ordering::Acquire)
                                    {
                                        break;
                                    }
                                    let _ = out_rx_evict.try_recv();
                                    msg = returned;
                                }
                                Err(async_channel::TrySendError::Closed(_)) => return,
                            }
                        }
                    }
                }
            }) {
            Ok(h) => Some(h),
            Err(err) => {
                eprintln!("[renku-spotlight] failed to spawn search worker: {err}");
                None
            }
        };

        (
            Self {
                mailbox,
                active_cancel: None,
                shutdown,
                generation: 0,
                worker,
            },
            out_rx,
        )
    }

    pub fn active_generation(&self) -> u64 {
        self.generation
    }

    /// Cancels any active or queued search immediately and submits `request`
    /// without ever blocking the caller thread.
    pub fn submit(&mut self, request: Req) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        let next_gen = self.generation;
        if let Some(active) = self.active_cancel.take() {
            active.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let mut st = self.mailbox.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.shutdown {
            if let Some(old) = st.pending.replace(PendingJob {
                generation: next_gen,
                request,
                cancel,
            }) {
                old.cancel.store(true, Ordering::Release);
            }
            self.mailbox.notify.notify_one();
        }
        next_gen
    }

    /// Cancels any active or queued search without submitting a new one.
    pub fn cancel_current(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
        if let Some(active) = self.active_cancel.take() {
            active.store(true, Ordering::Release);
        }
        let mut st = self.mailbox.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = st.pending.take() {
            old.cancel.store(true, Ordering::Release);
        }
    }
}

impl<Req: Send + 'static> Drop for AsyncSearchWorker<Req> {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(active) = self.active_cancel.take() {
            active.store(true, Ordering::Release);
        }
        {
            let mut st = self.mailbox.state.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending = None;
        }
        self.mailbox.notify.notify_all();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn latest_search_cancels_stale_jobs_and_delivers_current_generation() {
        let (mut worker, rx) = AsyncSearchWorker::new(|query: String, cancel: &AtomicBool| {
            if query == "slow" {
                for _ in 0..40 {
                    if cancel.load(Ordering::Acquire) {
                        return "cancelled".to_string();
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
            format!("hits:{query}")
        });

        let g1 = worker.submit("slow".to_string());
        thread::sleep(Duration::from_millis(15));
        let g2 = worker.submit("fast".to_string());
        assert!(g2 > g1);

        let resp = rx.recv_blocking().expect("receive latest result");
        assert_eq!(resp.generation, g2);
        assert_eq!(resp.payload, "hits:fast");
        assert_eq!(worker.active_generation(), g2);
    }

    #[test]
    fn worker_exclusively_owns_mutable_state_and_joins_cleanly_on_drop() {
        let mut count = 0u32;
        let (mut worker, rx) = AsyncSearchWorker::new(move |query: String, _cancel: &AtomicBool| {
            count += 1;
            format!("{count}:{query}")
        });
        let _ = worker.submit("a".to_string());
        assert_eq!(rx.recv_blocking().unwrap().payload, "1:a");
        let _ = worker.submit("b".to_string());
        assert_eq!(rx.recv_blocking().unwrap().payload, "2:b");
        drop(worker);
        assert!(rx.recv_blocking().is_err());
    }

    #[test]
    fn burst_submit_never_blocks_and_full_output_preserves_latest_response() {
        use std::sync::Barrier;
        use std::time::Instant;

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let entered_bg = Arc::clone(&entered);
        let release_bg = Arc::clone(&release);

        let (mut worker, rx) = AsyncSearchWorker::new(move |id: u32, _cancel: &AtomicBool| {
            if id == 1 {
                entered_bg.wait();
                release_bg.wait();
            }
            id
        });
        let _ = worker.submit(1);
        entered.wait();

        let t0 = Instant::now();
        let mut last_gen = 0;
        for id in 2..=150 {
            last_gen = worker.submit(id);
        }
        assert!(
            t0.elapsed() < Duration::from_millis(200),
            "burst submit must never block the UI thread"
        );
        release.wait();

        let resp = rx.recv_blocking().expect("latest search response");
        assert_eq!(resp.generation, last_gen);
        assert_eq!(resp.payload, 150);

        drop(worker);
        let (mut worker2, rx2) = AsyncSearchWorker::new(|id: u32, _cancel: &AtomicBool| id);
        let mut latest_gen = 0;
        for id in 1..=(MAX_SEARCH_OUT_CAP as u32 + 6) {
            latest_gen = worker2.submit(id);
            thread::sleep(Duration::from_millis(2));
        }
        thread::sleep(Duration::from_millis(25));
        let mut items = Vec::new();
        while let Ok(r) = rx2.try_recv() {
            items.push(r);
        }
        let last = items.last().expect("latest response must not be dropped");
        assert_eq!(last.generation, latest_gen);
        assert_eq!(last.payload, MAX_SEARCH_OUT_CAP as u32 + 6);
    }
}
