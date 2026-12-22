//! Work that may take a while, off the window thread.
#![expect(unsafe_code, reason = "COM is started through FFI")]

use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::core::Result;

use super::window::{Waker, Window};

/// COM, for as long as this value lives: apartment-threaded here, on the window
/// thread, where the clipboard needs it, and free-threaded on every other.
pub struct Com(());

impl Com {
    pub fn start() -> Result<Self> {
        // SAFETY: called once, on the window thread, before anything uses COM.
        unsafe {
            // Kept until the process ends. Without it the free-threaded
            // apartment would go whenever no job runs, and take with it the
            // media session manager that is kept from one job to the next.
            CoIncrementMTAUsage()?;
            OleInitialize(None)?;
        }
        Ok(Self(()))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: undoes the call in `start`, on the same thread.
        unsafe { OleUninitialize() };
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// A thread for the shell's objects, which want an apartment of their own.
///
/// It does its jobs one after the other. Once this value is gone it finishes the
/// ones it still has, and ends.
pub struct ShellThread(Sender<Job>);

impl ShellThread {
    pub fn start() -> std::io::Result<Self> {
        let (sender, jobs) = channel::<Job>();
        std::thread::Builder::new()
            .name("shell".to_owned())
            .spawn(move || {
                // SAFETY: the first and the last thing on this thread, and
                // undone only if it was done.
                let started =
                    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
                for job in jobs {
                    job();
                }
                if started.is_ok() {
                    // SAFETY: as above.
                    unsafe { CoUninitialize() };
                }
            })?;
        Ok(Self(sender))
    }
}

/// Runs jobs for one window and brings back what they return.
///
/// When the window goes, results still on their way are dropped with it.
pub struct Background<T> {
    sender: Sender<T>,
    receiver: Receiver<T>,
    waker: Waker,
}

impl<T: Send + 'static> Background<T> {
    /// `window` is woken when a result is waiting.
    pub fn new(window: &Window) -> Self {
        let (sender, receiver) = channel();
        Self {
            sender,
            receiver,
            waker: window.waker(),
        }
    }

    pub fn run(&self, job: impl FnOnce() -> T + Send + 'static) {
        windows_threading::submit(self.delivered(job));
    }

    pub fn run_on(&self, thread: &ShellThread, job: impl FnOnce() -> T + Send + 'static) {
        // The thread is there for as long as anyone can ask it for something.
        let _ = thread.0.send(Box::new(self.delivered(job)));
    }

    /// Takes a result from a thread that does more than one job.
    pub fn reporter(&self) -> impl FnOnce(T) + Send + 'static {
        let (sender, waker) = (self.sender.clone(), self.waker);
        move |result| {
            if sender.send(result).is_ok() {
                waker.wake();
            }
        }
    }

    fn delivered(&self, job: impl FnOnce() -> T + Send + 'static) -> impl FnOnce() + Send + 'static {
        let report = self.reporter();
        move || report(job())
    }

    pub fn next(&self) -> Option<T> {
        self.receiver.try_recv().ok()
    }
}
