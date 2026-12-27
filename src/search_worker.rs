// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Cancellable single-slot background search worker for slow providers
//! (BFS `BQuery`, indexed BFS metadata queries, and external capability plugins)
//! built on an `mpsc` drain-to-latest command channel with caller-owned
//! generation tracking and deterministic thread join on `Drop` (zero `Mutex`,
//! `Condvar`, or `Arc<AtomicU64>`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const MAX_SEARCH_CMD_CAP: usize = 16;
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

enum WorkerCmd<Req> {
    Submit(PendingJob<Req>),
    Cancel,
}

pub struct AsyncSearchWorker<Req: Send + 'static> {
    cmd_tx: Option<mpsc::SyncSender<WorkerCmd<Req>>>,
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
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<WorkerCmd<Req>>(MAX_SEARCH_CMD_CAP);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);

        let worker = match thread::Builder::new()
            .name("spotlight-search-worker".to_string())
            .spawn(move || {
                let mut pending: Option<PendingJob<Req>> = None;

                let apply_cmd =
                    |cmd: WorkerCmd<Req>, pending: &mut Option<PendingJob<Req>>| match cmd {
                        WorkerCmd::Submit(job) => {
                            if let Some(old) = pending.replace(job) {
                                old.cancel.store(true, Ordering::Release);
                            }
                        }
                        WorkerCmd::Cancel => {
                            if let Some(old) = pending.take() {
                                old.cancel.store(true, Ordering::Release);
                            }
                        }
                    };

                loop {
                    if shutdown_bg.load(Ordering::Acquire) {
                        return;
                    }
                    if pending.is_none() {
                        match cmd_rx.recv() {
                            Ok(cmd) => apply_cmd(cmd, &mut pending),
                            Err(_) => return,
                        }
                    }

                    loop {
                        match cmd_rx.try_recv() {
                            Ok(cmd) => apply_cmd(cmd, &mut pending),
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => return,
                        }
                    }

                    let Some(job) = pending.take() else {
                        continue;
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
                        for _ in 0..25 {
                            match out_tx.try_send(msg) {
                                Ok(()) => break,
                                Err(async_channel::TrySendError::Full(returned)) => {
                                    if job.cancel.load(Ordering::Acquire)
                                        || shutdown_bg.load(Ordering::Acquire)
                                    {
                                        break;
                                    }
                                    msg = returned;
                                    thread::sleep(Duration::from_millis(2));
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
                cmd_tx: Some(cmd_tx),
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

    /// Cancels any active or queued search immediately and submits `request`.
    pub fn submit(&mut self, request: Req) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        let next_gen = self.generation;
        if let Some(active) = self.active_cancel.take() {
            active.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(WorkerCmd::Submit(PendingJob {
                generation: next_gen,
                request,
                cancel,
            }));
        }
        next_gen
    }

    /// Cancels any active or queued search without submitting a new one.
    pub fn cancel_current(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
        if let Some(active) = self.active_cancel.take() {
            active.store(true, Ordering::Release);
        }
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.try_send(WorkerCmd::Cancel);
        }
    }
}

impl<Req: Send + 'static> Drop for AsyncSearchWorker<Req> {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(active) = self.active_cancel.take() {
            active.store(true, Ordering::Release);
        }
        drop(self.cmd_tx.take());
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
}
