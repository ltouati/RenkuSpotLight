// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Cancellable single-slot background search worker for slow providers
//! (BFS `BQuery`, indexed BFS metadata queries, and external capability plugins).
//!
//! Guarantees that typing never blocks the GPUI UI thread and stale queries are
//! cancelled immediately when a newer keystroke arrives.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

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

struct SharedState<Req> {
    pending: Option<PendingJob<Req>>,
    active_cancel: Option<Arc<AtomicBool>>,
    shutdown: bool,
}

pub struct AsyncSearchWorker<Req: Send + 'static> {
    shared: Arc<(Mutex<SharedState<Req>>, Condvar)>,
    generation: Arc<AtomicU64>,
}

impl<Req: Send + 'static> AsyncSearchWorker<Req> {
    pub fn new<Res, F>(executor: F) -> (Self, async_channel::Receiver<SearchResponse<Res>>)
    where
        Res: Send + 'static,
        F: Fn(Req, &AtomicBool) -> Res + Send + 'static,
    {
        let shared = Arc::new((
            Mutex::new(SharedState {
                pending: None,
                active_cancel: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let generation = Arc::new(AtomicU64::new(0));
        let (tx, rx) = async_channel::unbounded();

        let worker_shared = Arc::clone(&shared);
        let worker_gen = Arc::clone(&generation);
        let _ = thread::Builder::new()
            .name("spotlight-search-worker".to_string())
            .spawn(move || {
                let (lock, cvar) = &*worker_shared;
                loop {
                    let job = {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while st.pending.is_none() && !st.shutdown {
                            st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        if st.shutdown {
                            return;
                        }
                        let next = st.pending.take().unwrap();
                        st.active_cancel = Some(Arc::clone(&next.cancel));
                        next
                    };

                    if job.cancel.load(Ordering::Acquire) {
                        continue;
                    }
                    let payload = executor(job.request, &job.cancel);
                    if !job.cancel.load(Ordering::Acquire)
                        && worker_gen.load(Ordering::Acquire) == job.generation
                    {
                        let _ = tx.send_blocking(SearchResponse {
                            generation: job.generation,
                            payload,
                        });
                    }
                }
            });

        (Self { shared, generation }, rx)
    }

    pub fn active_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Cancels any active or queued search immediately and submits `request`.
    pub fn submit(&self, request: Req) -> u64 {
        let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let (lock, cvar) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = st.pending.take() {
            prev.cancel.store(true, Ordering::Release);
        }
        if let Some(active) = st.active_cancel.as_ref() {
            active.store(true, Ordering::Release);
        }
        st.pending = Some(PendingJob {
            generation: next_gen,
            request,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        cvar.notify_one();
        next_gen
    }

    /// Cancels any active or queued search without submitting a new one.
    pub fn cancel_current(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let (lock, _cvar) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = st.pending.take() {
            prev.cancel.store(true, Ordering::Release);
        }
        if let Some(active) = st.active_cancel.as_ref() {
            active.store(true, Ordering::Release);
        }
    }
}

impl<Req: Send + 'static> Drop for AsyncSearchWorker<Req> {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.shutdown = true;
        if let Some(prev) = st.pending.take() {
            prev.cancel.store(true, Ordering::Release);
        }
        if let Some(active) = st.active_cancel.as_ref() {
            active.store(true, Ordering::Release);
        }
        cvar.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn latest_search_cancels_stale_jobs_and_delivers_current_generation() {
        let (worker, rx) = AsyncSearchWorker::new(|query: String, cancel: &AtomicBool| {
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
}
