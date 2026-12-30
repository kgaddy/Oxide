//! The system's open and save dialogs, without making the app wait.
//!
//! A dialog that blocks until it's closed runs inside the frame that asked
//! for it, while macOS keeps sending the window events. winit aborts the app
//! when one of those arrives in the middle of a frame. So a dialog is only
//! asked for here ([`OxideApp::ask_file`]), opened once the frame is over,
//! and answered in a later frame ([`OxideApp::file_dialog_frame`]).

use std::future::Future;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use eframe::egui;
use rfd::{AsyncFileDialog, FileHandle};

use super::OxideApp;
use super::files::PendingAction;
use crate::settings::DialogFolder;

/// Which dialog to show.
#[derive(Clone, Copy)]
pub enum Ask {
    OpenFile,
    OpenFiles,
    SaveFile,
}

/// What the chosen file is for.
#[derive(Clone, PartialEq, Debug)]
pub enum FileJob {
    OpenPainting,
    /// Save the painting, then do what was waiting for it ("Save changes?").
    SavePainting {
        then: Option<PendingAction>,
    },
    Export,
    ImportImage,
    ImportLayers,
    ImportScript,
    ImportTips,
    ImportPalette,
    ReferenceImage,
    SaveRecording,
}

impl FileJob {
    /// The kind of folder to remember for next time (palettes always start
    /// in their library).
    fn folder(&self) -> Option<DialogFolder> {
        Some(match self {
            FileJob::OpenPainting | FileJob::SavePainting { .. } | FileJob::ImportLayers => DialogFolder::Paintings,
            FileJob::Export => DialogFolder::Exports,
            FileJob::ImportImage | FileJob::ReferenceImage => DialogFolder::Images,
            FileJob::ImportScript | FileJob::SaveRecording => DialogFolder::Recordings,
            FileJob::ImportTips => DialogFolder::Tips,
            FileJob::ImportPalette => return None,
        })
    }
}

/// The dialog that's up (there's only ever one).
pub struct OpenDialog {
    job: FileJob,
    /// Not shown yet: it opens at the end of the frame that asked for it.
    request: Option<(AsyncFileDialog, Ask)>,
    /// The chosen files; empty = cancelled.
    answer: Receiver<Vec<PathBuf>>,
    sender: Option<Sender<Vec<PathBuf>>>,
}

impl OpenDialog {
    fn new(dialog: AsyncFileDialog, ask: Ask, job: FileJob) -> Self {
        let (sender, answer) = channel();
        OpenDialog { job, request: Some((dialog, ask)), answer, sender: Some(sender) }
    }

    /// The chosen files (empty = cancelled), or None while it's still open.
    fn poll(&self) -> Option<Vec<PathBuf>> {
        match self.answer.try_recv() {
            Ok(paths) => Some(paths),
            Err(TryRecvError::Empty) => None,
            // The dialog went away without an answer: don't wait forever.
            Err(TryRecvError::Disconnected) => Some(Vec::new()),
        }
    }
}

impl OxideApp {
    /// Show a dialog; [`OxideApp::file_chosen`] gets the answer. Ignored if
    /// one is already open.
    pub(super) fn ask_file(&mut self, dialog: AsyncFileDialog, ask: Ask, job: FileJob) {
        if self.file_dialog.is_none() {
            self.file_dialog = Some(OpenDialog::new(dialog, ask, job));
        }
    }

    /// Last thing in every frame: open the dialog that was asked for, block
    /// the app while it's up, and act on the answer.
    pub(super) fn file_dialog_frame(&mut self, ctx: &egui::Context) {
        let Some(open) = &mut self.file_dialog else { return };
        if let (Some((dialog, ask)), Some(sender)) = (open.request.take(), open.sender.take()) {
            show(dialog, ask, sender, ctx.clone());
        }
        if let Some(paths) = open.poll() {
            let job = self.file_dialog.take().expect("checked above").job;
            self.file_chosen(job, paths, ctx);
            ctx.request_repaint();
            return;
        }
        // Keeps the mouse and pen off the canvas and the panels.
        egui::Modal::new(egui::Id::new("file-dialog")).show(ctx, |ui| ui.label("Choose a file in the dialog…"));
    }

    fn file_chosen(&mut self, job: FileJob, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let Some(path) = paths.first().cloned() else {
            if job == FileJob::SaveRecording {
                self.info("Still recording (not saved). Press Stop again to save.");
            }
            return; // Cancelled (so is anything waiting for the save).
        };
        if let Some(kind) = job.folder() {
            self.remember_folder(kind, &path);
        }
        match job {
            FileJob::OpenPainting => self.open_path(path),
            FileJob::SavePainting { then } => {
                if self.save_to(&path.with_extension("oxide"))
                    && let Some(action) = then
                {
                    self.perform(action, ctx);
                }
            }
            FileJob::Export => self.export_to(&path),
            FileJob::ImportImage => self.import_image_file(&path),
            FileJob::ImportLayers => self.import_layers_from(&path),
            FileJob::ImportScript => self.import_script_file(&path),
            FileJob::ImportTips => self.import_tip_files(&paths, ctx),
            FileJob::ImportPalette => self.import_palette_file(&path, ctx),
            FileJob::ReferenceImage => self.load_reference_image(&path),
            FileJob::SaveRecording => self.save_recording(&path),
        }
    }
}

/// Open the dialog and send what was chosen, then wake the app.
fn show(dialog: AsyncFileDialog, ask: Ask, sender: Sender<Vec<PathBuf>>, ctx: egui::Context) {
    let open = move || match ask {
        Ask::OpenFile => answer(dialog.pick_file(), |f| vec![f.path().to_path_buf()], sender, ctx),
        Ask::OpenFiles => answer(dialog.pick_files(), |fs| fs.iter().map(|f| f.path().to_path_buf()).collect(), sender, ctx),
        Ask::SaveFile => answer(dialog.save_file(), |f: FileHandle| vec![f.path().to_path_buf()], sender, ctx),
    };
    // macOS opens dialogs on the main thread. Queued, so it happens between
    // frames: opening one also sends the window events.
    #[cfg(target_os = "macos")]
    dispatch2::DispatchQueue::main().exec_async(open);
    #[cfg(not(target_os = "macos"))]
    open();
}

/// Wait for the dialog on a thread of its own.
fn answer<T: 'static>(
    chosen: impl Future<Output = Option<T>> + Send + 'static,
    paths: impl FnOnce(T) -> Vec<PathBuf> + Send + 'static,
    sender: Sender<Vec<PathBuf>>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let paths = pollster::block_on(chosen).map(paths).unwrap_or_default();
        // (Fails only if the app is closing.)
        let _ = sender.send(paths);
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(job: FileJob) -> (OpenDialog, Sender<Vec<PathBuf>>) {
        let mut open = OpenDialog::new(AsyncFileDialog::new(), Ask::SaveFile, job);
        let sender = open.sender.take().unwrap();
        (open, sender)
    }

    #[test]
    fn waits_until_a_file_is_chosen() {
        let (open, sender) = asked(FileJob::SavePainting { then: Some(PendingAction::Quit) });
        assert_eq!(open.poll(), None, "still open");
        let egui = egui::Context::default();
        answer(async { Some("sky.oxide") }, |p| vec![p.into()], sender, egui);
        let paths = open.answer.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(paths, [PathBuf::from("sky.oxide")]);
        assert_eq!(open.job, FileJob::SavePainting { then: Some(PendingAction::Quit) }, "what to do after saving is kept");
    }

    #[test]
    fn cancelling_or_losing_the_dialog_is_an_empty_answer() {
        let (open, sender) = asked(FileJob::Export);
        sender.send(Vec::new()).unwrap();
        assert_eq!(open.poll(), Some(Vec::new()));

        let (open, sender) = asked(FileJob::Export);
        drop(sender);
        assert_eq!(open.poll(), Some(Vec::new()), "doesn't block the app forever");
    }
}
