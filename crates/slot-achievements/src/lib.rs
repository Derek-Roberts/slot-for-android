//! Optional, softcore RetroAchievements. Emulator threads only copy RAM into a bounded,
//! nonblocking queue; evaluation/storage and HTTPS each have their own worker.
mod badges;
mod core;
mod library;
mod network;
mod psx_decompress;
mod psx_hash;
mod runtime;
mod storage;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub use badges::{load_badge, BadgeImage};
use slot_retro::RetroCore;
use storage::{Config, Store, Unlock};

const RAM_SIZE: usize = 0x58000;
// Address-space coverage for every console but the GBA: which bytes of
// the snapshot a core actually mapped (GB/GBC 0x17000, SNES 0x40000).
const COVERAGE_SIZE: usize = 0x40000;
// PlayStation 1 main RAM is 2 MiB (0x000000..0x1FFFFF); bound its in-flight
// frame pool to keep peak heap modest on handhelds. runtime.c treats console 12
// as a flat contiguous RAM block, so no 2 MiB coverage mask is allocated.
const PSX_RAM_SIZE: usize = 0x200000;
const PSX_COVERAGE_SIZE: usize = 0;
const PSX_FRAME_CAP: usize = 8;

pub(crate) fn ram_size(console: u32) -> usize {
    if console == 12 { PSX_RAM_SIZE } else { RAM_SIZE }
}

pub(crate) fn coverage_size(console: u32) -> usize {
    if console == 12 { PSX_COVERAGE_SIZE } else { COVERAGE_SIZE }
}

pub(crate) fn frame_cap(console: u32) -> usize {
    if console == 12 { PSX_FRAME_CAP } else { QUEUE_SIZE + 1 }
}

/// RetroAchievements console IDs slot. evaluates: Mega Drive 1, SNES 3,
/// GB 4, GBA 5, GBC 6, NES 7, PC Engine 8, Master System 11, PlayStation 12,
/// Lynx 13, Neo Geo Pocket 14, Game Gear 15, Pokemon mini 24, Arcade 27,
/// WonderSwan 53.
pub fn supported_console(console: u32) -> bool {
    // Mega Drive, SNES, GB, GBA, GBC, NES, then the 3.0 systems: Master
    // System 11, Lynx 13, Neo Geo Pocket 14, Game Gear 15, Pokemon mini 24,
    // WonderSwan 53, then 3.2's: PC Engine 8, Arcade 27 (Neo Geo sets on
    // FinalBurn Neo), and PlayStation 12.
    matches!(console, 1 | 3 | 4..=8 | 11 | 12 | 13 | 14 | 15 | 24 | 27 | 53)
}

/// Compute the RetroAchievements PlayStation 1 disc hash (rc_hash_psx) for
/// `.chd`, `.pbp`, `.cue`, `.iso`, or `.m3u` files.
pub fn hash_psx_file(path: &std::path::Path) -> Result<String, String> {
    psx_hash::hash_psx(path)
}

/// Whether a ROM run as `rom` can play `game`'s set: the same console, or a
/// Game Boy set on a Game Boy Color ROM. RetroAchievements files colourised
/// "DX" hacks under the original Game Boy game; the Game Boy's memory is the
/// Game Boy Color's, at the same addresses, so RetroArch plays that set on
/// them (#117).
pub(crate) fn same_console(rom: u32, game: u32) -> bool {
    rom == game || (rom == 6 && game == 4)
}
// RetroArch evaluates every real frame. Here a frame the worker cannot take
// is lost and resets all progress ("Achievement tracking interrupted"), so
// the queue must absorb an unlock's fsync or a Fast Forward burst: about
// half a second at 1x. Snapshots are allocated only while the worker lags.
const QUEUE_SIZE: usize = 32;
// F10: if nothing arrives, poll HTTP preparation / award retries at most
// four times per second. Frames and controls signal the evaluator instantly.
const EVALUATOR_IDLE_WATCHDOG: Duration = Duration::from_millis(250);

#[cfg(target_os = "android")]
#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char,
        text: *const std::ffi::c_char) -> i32;
}

/// Where the app keeps its own journal (the player's exported logs): Android
/// keeps only minutes of logcat on some handhelds.
static JOURNAL: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

/// The app's journal also gets these diagnostics, from then on.
pub fn journal_to(write: fn(&str)) {
    let _ = JOURNAL.set(write);
}

/// Diagnostics reach logcat on the device (tag Slot), stderr elsewhere.
fn log(message: &str) {
    if let Some(write) = JOURNAL.get() {
        write(&format!("slot-ra: {message}"));
    }
    #[cfg(target_os = "android")]
    if let Ok(text) = std::ffi::CString::new(format!("slot-ra: {message}")) {
        unsafe {
            __android_log_write(4, c"Slot".as_ptr(), text.as_ptr());
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("slot: {message}");
}

fn wake_evaluator(wake: &mpsc::SyncSender<()>) {
    // Coalesce signals: only one pending wake is necessary. Never allow a
    // network/evaluator wakeup to backpressure a libretro frame or Android UI.
    let _ = wake.try_send(());
}

/// A passive shelf indicator. Reading it never acquires a worker's lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SyncStatus {
    Disabled,
    Syncing,
    Ready,
    Offline,
    Attention,
}

/// What the HTTP worker is doing or waiting on, in one or two words.
/// Read with [`Service::sync_detail`]; it refines [`SyncStatus`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SyncDetail {
    None,
    /// Game metadata for the library is being cached.
    Games,
    /// Badge and game icon images are being cached.
    Badges,
    /// A download failed for a moment; it is retried automatically.
    Retrying,
    /// The account is missing or the server refused the login.
    Login,
    /// The server answered with an error.
    Server,
    /// Config, cache files or saved unlocks could not be read or written.
    Storage,
}

#[derive(Default)]
struct Status {
    network: AtomicU8,
    detail: AtomicU8,
    unsaved: AtomicBool,
    reconnect: AtomicBool,
    // Zero means unknown; otherwise percent + 1, keeping Default valid.
    progress: AtomicU8,
    pending: AtomicBool,
    // Shared only by the evaluator and HTTP workers, never gameplay/UI.
    presence: Mutex<Option<(u64, String)>>,
    indicators: Mutex<Option<IndicatorSnapshot>>,
}

impl Status {
    fn set(&self, value: SyncStatus) {
        self.network.store(value as u8, Ordering::Release);
    }

    fn explain(&self, value: SyncStatus, detail: SyncDetail) {
        self.detail.store(detail as u8, Ordering::Release);
        self.set(value);
    }

    fn detail(&self) -> SyncDetail {
        if self.unsaved.load(Ordering::Acquire) {
            return SyncDetail::Storage;
        }
        match self.detail.load(Ordering::Acquire) {
            1 => SyncDetail::Games,
            2 => SyncDetail::Badges,
            3 => SyncDetail::Retrying,
            4 => SyncDetail::Login,
            5 => SyncDetail::Server,
            6 => SyncDetail::Storage,
            _ => SyncDetail::None,
        }
    }

    fn get(&self) -> SyncStatus {
        if self.unsaved.load(Ordering::Acquire) {
            return SyncStatus::Attention;
        }
        match self.network.load(Ordering::Acquire) {
            0 => SyncStatus::Disabled,
            1 => SyncStatus::Syncing,
            2 => SyncStatus::Ready,
            3 => SyncStatus::Offline,
            _ => SyncStatus::Attention,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Status,
    Earned,
    /// Every achievement of the game now unlocked (RetroArch's completion
    /// placard), shown with the game's icon (3.2.3-beta16).
    Completed,
    Synced { id: u32, deferred: bool },
}

#[derive(Clone, Debug)]
pub struct Notice {
    /// Local cached image, read only by the notification raster worker.
    pub badge: Option<PathBuf>,
    pub generation: u64,
    pub title: String,
    pub detail: String,
    pub kind: NoticeKind,
    pub award_id: Option<u32>,
}

impl Notice {
    fn status(generation: u64, title: &str) -> Self {
        // Background diagnostics only; routine status is represented by the shelf icon.
        log(title);
        Self {
            badge: None,
            generation,
            title: title.into(),
            detail: String::new(),
            kind: NoticeKind::Status,
            award_id: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct IndicatorSnapshot {
    pub generation: u64,
    pub challenges: Vec<IndicatorBadge>,
    pub progress: Option<IndicatorBadge>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct IndicatorBadge {
    pub id: u32,
    pub badge: Option<PathBuf>,
    pub text: String,
}

enum Control {
    Load(network::Load),
    Unload(u64),
    Flush(Arc<AtomicBool>),
    Shutdown,
    // Android's SAF scanner sends only full-ROM MD5s; no ROM bytes go over HTTP.
    PrefetchHash(String, u32),
}

struct Frame {
    generation: u64,
    sequence: u64,
    timeline: u64,
    earned_at: u64,
    ram: Vec<u8>,
    valid: [usize; 3],
    console: u32,
    recycle: mpsc::SyncSender<Vec<u8>>,
}

/// Outlives games, so pending unlocks sync while the player is on the shelf, too.
pub struct Service {
    controls: mpsc::Sender<Control>,
    frames: mpsc::SyncSender<Frame>,
    wake: mpsc::SyncSender<()>,
    notices: mpsc::Receiver<Notice>,
    enabled: Arc<AtomicBool>,
    current: Arc<AtomicU64>,
    flushing: AtomicBool,
    flushed: Arc<AtomicBool>,
    status: Arc<Status>,
    stopping: AtomicBool,
    evaluator_stopped: Arc<AtomicBool>,
    http_shutdown: Arc<AtomicBool>,
    http_stopped: Arc<AtomicBool>,
}

impl Service {
    pub fn start(root: PathBuf) -> Self {
        Self::start_with(root, network::Http::new())
    }

    fn start_with(root: PathBuf, transport: impl network::Transport + Send + 'static) -> Self {
        let (controls, control_rx) = mpsc::channel();
        let (frames, frame_rx) = mpsc::sync_channel(QUEUE_SIZE);
        let (wake, wake_rx) = mpsc::sync_channel(1);
        let network_signal = wake.clone();
        let (notice_tx, notices) = mpsc::channel();
        let enabled = Arc::new(AtomicBool::new(false));
        let current = Arc::new(AtomicU64::new(0));
        let flushed = Arc::new(AtomicBool::new(false));
        let worker_flushed = flushed.clone();
        let worker_enabled = enabled.clone();
        let evaluator_stopped = Arc::new(AtomicBool::new(false));
        let http_shutdown = Arc::new(AtomicBool::new(false));
        // No HTTP thread exists until initialization reaches network startup.
        // Early configuration failure must not strand the shutdown barrier.
        let http_stopped = Arc::new(AtomicBool::new(true));
        let eval_done = evaluator_stopped.clone();
        let network_stop = http_shutdown.clone();
        let network_done = http_stopped.clone();
        let status = Arc::new(Status::default());
        let worker_status = status.clone();
        let spawned = std::thread::Builder::new()
            .name("slot-ra".into())
            .spawn(move || {
                run(
                    root,
                    worker_enabled.clone(),
                    control_rx,
                    frame_rx,
                    wake_rx,
                    network_signal,
                    notice_tx,
                    worker_status,
                    network_stop,
                    network_done,
                    transport,
                );
                worker_enabled.store(false, Ordering::Release);
                worker_flushed.store(true, Ordering::Release);
                eval_done.store(true, Ordering::Release);
            });
        if spawned.is_err() {
            status.set(SyncStatus::Attention);
            flushed.store(true, Ordering::Release);
            evaluator_stopped.store(true, Ordering::Release);
            http_stopped.store(true, Ordering::Release);
            eprintln!("slot: achievements worker could not start");
        }
        Self {
            controls,
            frames,
            wake,
            notices,
            enabled,
            current,
            flushing: AtomicBool::new(false),
            flushed,
            status,
            stopping: AtomicBool::new(false),
            evaluator_stopped,
            http_shutdown,
            http_stopped,
        }
    }

    pub fn sync_progress(&self) -> Option<u8> {
        self.status.progress.load(Ordering::Acquire).checked_sub(1)
    }

    pub fn sync_pending(&self) -> bool {
        self.status.pending.load(Ordering::Acquire) || self.status.unsaved.load(Ordering::Acquire)
    }

    /// Critical distinction for account sign-out: an award still waiting for
    /// a successful atomic write is NOT safe to discard with the process.
    pub fn has_unsaved_awards(&self) -> bool {
        self.status.unsaved.load(Ordering::Acquire)
    }

    pub fn sync_status(&self) -> SyncStatus {
        self.status.get()
    }

    pub fn sync_detail(&self) -> SyncDetail {
        self.status.detail()
    }

    /// The Wi-Fi worker observed a new connection. Wake retries without blocking the UI.
    pub fn network_available(&self) {
        self.status.reconnect.store(true, Ordering::Release);
    }

    /// Enqueue one uncompressed GBA ROM hash without touching the network or the UI.
    /// The HTTP worker deduplicates hashes and throttles all requests.
    pub fn prefetch_rom_hash(&self, hash: &str) -> bool {
        self.prefetch_rom_hash_for_console(hash, 5)
    }

    pub fn prefetch_rom_hash_for_console(&self, hash: &str, console: u32) -> bool {
        if !supported_console(console)
            || hash.len() != 32 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return false;
        }
        let sent = self.controls.send(Control::PrefetchHash(hash.to_ascii_lowercase(), console)).is_ok();
        if sent { wake_evaluator(&self.wake); }
        sent
    }

    /// Poll during power-off. The UI keeps rendering while the evaluator drains final
    /// frames and fsyncs their awards; an HTTP request is never part of this barrier.
    pub fn flush_ready(&self) -> bool {
        if !self.flushing.swap(true, Ordering::AcqRel) {
            if self.controls.send(Control::Flush(self.flushed.clone())).is_err() {
                self.flushed.store(true, Ordering::Release);
            } else {
                wake_evaluator(&self.wake);
            }
        }
        self.flushed.load(Ordering::Acquire)
    }

    /// Nonblocking two-worker shutdown for Android in-place account logout.
    /// Caller must first pass flush_ready and the no-unsaved-awards barrier.
    /// Never remove auth/config while either old-account worker may still run.
    pub fn shutdown_ready(&self) -> bool {
        if !self.flushed.load(Ordering::Acquire) || self.has_unsaved_awards() {
            return false;
        }
        if !self.stopping.swap(true, Ordering::AcqRel) {
            self.http_shutdown.store(true, Ordering::Release);
            if self.controls.send(Control::Shutdown).is_ok() {
                wake_evaluator(&self.wake);
            }
        }
        self.evaluator_stopped.load(Ordering::Acquire)
            && self.http_stopped.load(Ordering::Acquire)
    }

    pub fn wrap(&self, core: Box<dyn RetroCore>) -> Box<dyn RetroCore> {
        self.wrap_for_console(core, 5)
    }

    /// MD=1, SNES=3, GB=4, GBA=5, GBC=6, NES=7; original rcheevos worker
    /// shared without forks.
    pub fn wrap_for_console(&self, core: Box<dyn RetroCore>, console: u32) -> Box<dyn RetroCore> {
        assert!(supported_console(console));
        Box::new(core::Tracked::new(core, self, console))
    }

    pub fn take_indicators(&self) -> Option<IndicatorSnapshot> {
        let snapshot = self.status.indicators.try_lock().ok()?.take()?;
        if snapshot.generation == self.current.load(Ordering::Acquire) {
            Some(snapshot)
        } else { Some(IndicatorSnapshot::default()) }
    }

    pub fn take_notice(&self) -> Option<Notice> {
        while let Ok(notice) = self.notices.try_recv() {
            // Earned notices survive an eject; stale loading notices do not.
            if matches!(notice.kind, NoticeKind::Earned | NoticeKind::Completed)
                || notice.generation == 0
                || notice.generation == self.current.load(Ordering::Acquire)
            {
                return Some(notice);
            }
        }
        None
    }
}

struct Playing {
    generation: u64,
    hash: String,
    console: u32,
    runtime: runtime::Runtime,
    achievements: BTreeMap<u32, storage::Achievement>,
    previous: Option<(u64, u64)>,
    warned_gap: bool,
    /// The achievements still to unlock, and the game's title, icon and
    /// count for its completion card; None when it cannot be completed
    /// here (some unsupported) or already was.
    left: std::collections::BTreeSet<u32>,
    completion: Option<(String, Option<PathBuf>, usize)>,
}

fn run(
    root: PathBuf,
    enabled: Arc<AtomicBool>,
    controls: mpsc::Receiver<Control>,
    frames: mpsc::Receiver<Frame>,
    wake: mpsc::Receiver<()>,
    wake_network: mpsc::SyncSender<()>,
    notices: mpsc::Sender<Notice>,
    status: Arc<Status>,
    http_shutdown: Arc<AtomicBool>,
    http_stopped: Arc<AtomicBool>,
    transport: impl network::Transport + Send + 'static,
) {
    let config_path = root.join("Config/retroachievements.toml");
    if !config_path.exists() {
        return;
    }
    let config = match Config::read(&config_path) {
        Ok(config) => config,
        Err(_) => {
            status.explain(SyncStatus::Attention, SyncDetail::Storage);
            let _ = notices.send(Notice::status(0, "Invalid RetroAchievements config"));
            return;
        }
    };
    if !config.enabled {
        return;
    }
    if config.username.trim().is_empty() {
        status.explain(SyncStatus::Attention, SyncDetail::Login);
        let _ = notices.send(Notice::status(0, "Achievements need an account"));
        return;
    }
    let store = match Store::open(&root, &config.username) {
        Ok(store) => Arc::new(Mutex::new(store)),
        Err(error) => {
            status.explain(SyncStatus::Attention, SyncDetail::Storage);
            let _ = notices.send(Notice::status(0, &error));
            return;
        }
    };
    let (loads, load_rx) = mpsc::channel();
    let (prefetch_tx, prefetch_rx) = mpsc::channel();
    let (prepared_tx, prepared_rx) = mpsc::channel();
    let network_store = store.clone();
    let network_notices = notices.clone();
    let cached_prepared = prepared_tx.clone();
    let network_status = status.clone();
    let network_stop = http_shutdown.clone();
    let network_done = http_stopped.clone();
    status.set(SyncStatus::Syncing);
    // The pending HTTPS worker must explicitly acknowledge exit before the
    // old account's token can be deleted.
    http_stopped.store(false, Ordering::Release);
    if std::thread::Builder::new()
        .name("slot-ra-http".into())
        .spawn(move || {
            network::run(
                root,
                config,
                network_store,
                load_rx,
                prefetch_rx,
                prepared_tx,
                wake_network,
                network_notices,
                network_status,
                network_stop,
                transport,
            );
            network_done.store(true, Ordering::Release);
        })
        .is_err()
    {
        http_stopped.store(true, Ordering::Release);
        status.set(SyncStatus::Attention);
        let _ = notices.send(Notice::status(0, "Achievements network worker failed"));
        return;
    }
    enabled.store(true, Ordering::Release);
    let mut generation = 0;
    let mut playing: Option<Playing> = None;
    let mut unsaved = BTreeMap::new();
    let mut retried = Instant::now();
    let mut presence_updated = Instant::now();
    let mut indicator_updated = Instant::now();
    let indicator_dir = store.lock().unwrap().dir.clone();
    let mut last_indicators = IndicatorSnapshot::default();
    loop {
        if retried.elapsed() >= Duration::from_secs(1) {
            retry_unsaved(&mut unsaved, &store, &notices);
            retried = Instant::now();
        }
        loop {
            // Frames queued before an eject/load must be evaluated before retiring that game.
            for _ in 0..QUEUE_SIZE {
                let Ok(frame) = frames.try_recv() else {
                    break;
                };
                evaluate(frame, &mut playing, &store, &notices, &mut unsaved);
            }
            match controls.try_recv() {
                Ok(Control::PrefetchHash(hash, console)) => {
                    let _ = prefetch_tx.send((hash, console));
                }
                Ok(Control::Flush(done)) => {
                    retry_unsaved(&mut unsaved, &store, &notices);
                    done.store(true, Ordering::Release);
                }
                Ok(Control::Shutdown) => {
                    retry_unsaved(&mut unsaved, &store, &notices);
                    status.unsaved.store(!unsaved.is_empty(), Ordering::Release);
                    if unsaved.is_empty() {
                        // The HTTP worker has its own cancellation flag and
                        // must separately acknowledge exit before auth deletion.
                        return;
                    }
                }
                Ok(Control::Load(load)) => {
                    generation = load.generation;
                    playing = None;
                    *status.presence.lock().unwrap() = None;
                    // Cached games can start evaluating even while the HTTP worker is
                    // waiting on a timeout or preparing another ROM in the library.
                    let dir = store.lock().unwrap().dir.clone();
                    if storage::read::<storage::Auth>(&dir.join("auth.json")).is_ok() {
                        let started = Instant::now();
                        let hash = library::hash(&dir, &load.path);
                        log(&format!("cart identified in {} ms", started.elapsed().as_millis()));
                        if let Ok(hash) = hash {
                            if let Ok((game, unlocked)) =
                                storage::read::<(storage::Game, std::collections::BTreeSet<u32>)>(
                                    &dir.join(format!("{hash}.json")),
                                )
                            {
                                if supported_console(game.console) {
                                    let _ = cached_prepared.send(network::Prepared {
                                        generation,
                                        hash,
                                        game,
                                        unlocked,
                                    });
                                }
                            }
                        }
                    }
                    let _ = loads.send(Some(load));
                }
                Ok(Control::Unload(id)) if id == generation => {
                    generation = 0;
                    playing = None;
                    *status.presence.lock().unwrap() = None;
                    let _ = loads.send(None);
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        for prepared in prepared_rx.try_iter() {
            if prepared.generation != generation {
                continue;
            }
            if let Some(game) = playing.as_mut() {
                // Preserve hits for unchanged definitions. Retire removed/unlocked entries
                // and activate new or revised definitions when online data arrives.
                game.runtime.activate_presence(&prepared.game.presence);
                let store = store.lock().unwrap();
                let mut updated = BTreeMap::new();
                for achievement in prepared.game.achievements {
                    if achievement.flags != 3
                        || prepared.unlocked.contains(&achievement.id)
                        || store.unlocks.contains_key(&achievement.id)
                        || unsaved.contains_key(&achievement.id)
                    {
                        continue;
                    }
                    let unchanged = game
                        .achievements
                        .get(&achievement.id)
                        .is_some_and(|old| old.definition == achievement.definition);
                    if unchanged
                        || game
                            .runtime
                            .activate(achievement.id, &achievement.definition)
                    {
                        updated.insert(achievement.id, achievement);
                    }
                }
                for id in game
                    .achievements
                    .keys()
                    .filter(|id| !updated.contains_key(id))
                {
                    game.runtime.deactivate(*id);
                }
                game.achievements = updated;
                continue;
            }
            let activating = Instant::now();
            let Some(mut runtime) = runtime::Runtime::new() else {
                continue;
            };
            runtime.activate_presence(&prepared.game.presence);
            let store = store.lock().unwrap();
            // Server unlocks plus locally recorded (including pending-sync)
            // awards, counted once and limited to core/official achievements.
            let total = prepared.game.achievements.iter()
                .filter(|achievement| achievement.flags == 3).count();
            let unlocked_count = prepared.game.achievements.iter()
                .filter(|achievement| achievement.flags == 3
                    && (prepared.unlocked.contains(&achievement.id)
                        || store.unlocks.contains_key(&achievement.id)
                        || unsaved.contains_key(&achievement.id)))
                .count();
            let game_icon = badges::game_icon_path(&store.dir, &prepared.game.image_icon);
            let mut achievements = BTreeMap::new();
            let mut unsupported = 0;
            for achievement in prepared.game.achievements {
                if achievement.flags != 3
                    || prepared.unlocked.contains(&achievement.id)
                    || store.unlocks.contains_key(&achievement.id)
                {
                    continue;
                }
                if runtime.activate(achievement.id, &achievement.definition) {
                    achievements.insert(achievement.id, achievement);
                } else {
                    unsupported += 1;
                }
            }
            drop(store);
            let left: std::collections::BTreeSet<u32> = achievements.keys().copied().collect();
            let completion = (prepared.game.id != 0 && unsupported == 0 && total > 0 && !left.is_empty())
                .then(|| (prepared.game.title.clone(), game_icon.clone(), total));
            log(&format!("tracking {} achievements ({unsupported} unsupported) after {} ms",
                achievements.len(), activating.elapsed().as_millis()));
            let title = if prepared.game.id == 0 {
                "No achievements for this ROM".into()
            } else {
                prepared.game.title
            };
            let detail = if prepared.game.id == 0 {
                String::new()
            } else if unsupported == 0 {
                format!("You have {unlocked_count} of {total} achievements unlocked")
            } else {
                format!("You have {unlocked_count} of {total} achievements unlocked ({unsupported} unsupported)")
            };
            let _ = notices.send(Notice {
                badge: game_icon,
                generation,
                title,
                detail,
                kind: NoticeKind::Status,
                award_id: None,
            });
            playing = Some(Playing {
                generation,
                hash: prepared.hash,
                console: prepared.game.console,
                runtime,
                achievements,
                previous: None,
                warned_gap: false,
                left,
                completion,
            });
            // Activating a large set takes over a second on the device
            // (Pokémon Emerald: 197 achievements). Frames queued meanwhile
            // predate tracking, and the queue overflowed behind them: start
            // from the next live frame, as RetroArch does once its set is
            // loaded, instead of reporting that gap as an interruption.
            for frame in frames.try_iter() {
                let _ = frame.recycle.try_send(frame.ram);
            }
        }
        // At most ten UI snapshots per second. A single latest value replaces
        // earlier progress, leaving the durable award queue entirely separate.
        if indicator_updated.elapsed() >= Duration::from_millis(100) {
            let next = playing.as_ref().map_or_else(IndicatorSnapshot::default, |game| {
                let badge = |id, text: &str| game.achievements.get(&id).map(|a| IndicatorBadge {
                    id, badge: badges::path(&indicator_dir, &a.badge), text: text.to_owned(),
                });
                IndicatorSnapshot {
                    generation: game.generation,
                    challenges: game.runtime.challenges().filter_map(|id| badge(id, "")).collect(),
                    progress: game.runtime.measured().and_then(|(id, value)| badge(id, value)),
                }
            });
            if next != last_indicators {
                *status.indicators.lock().unwrap() = Some(next.clone());
                last_indicators = next;
            }
            indicator_updated = Instant::now();
        }
        // F10: frames and controls now wake this worker immediately with
        // a bounded, nonblocking notification. On silence (paused, ejected,
        // sleeping), park for 250ms rather than polling at 5/40/100ms.
        // Retain a watchdog to consume HTTP-prepared games, retry unsaved
        // awards every second and refresh rich presence even if no signal.
        match wake.recv_timeout(EVALUATOR_IDLE_WATCHDOG) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if presence_updated.elapsed() >= Duration::from_secs(1) {
            *status.presence.lock().unwrap() = playing
                .as_ref()
                .map(|game| (game.generation, game.runtime.presence()));
            presence_updated = Instant::now();
        }
        status.unsaved.store(!unsaved.is_empty(), Ordering::Release);
    }
}

fn evaluate(
    frame: Frame,
    playing: &mut Option<Playing>,
    store: &Arc<Mutex<Store>>,
    notices: &mpsc::Sender<Notice>,
    unsaved: &mut BTreeMap<u32, (Unlock, Notice)>,
) {
    if let Some(game) = playing
        .as_mut()
        .filter(|g| g.generation == frame.generation)
    {
        if let Some((sequence, timeline)) = game.previous {
            if timeline != frame.timeline || sequence + 1 != frame.sequence {
                game.runtime.reset();
                if timeline == frame.timeline {
                    log(&format!("achievements skipped {} frames",
                        frame.sequence.saturating_sub(sequence + 1)));
                }
                if timeline == frame.timeline && !game.warned_gap {
                    let _ = notices.send(Notice::status(
                        game.generation,
                        "Achievement tracking interrupted",
                    ));
                    game.warned_gap = true;
                }
            }
        }
        game.previous = Some((frame.sequence, frame.timeline));
        if frame.valid[0] == 0 || (frame.console == 5 && frame.valid[1] == 0) {
            game.runtime.clear_indicators();
            if !game.warned_gap {
                let _ = notices.send(Notice::status(
                    game.generation,
                    if frame.console == 3 {
                        // Pinned bsnes exposes neither system RAM nor libretro
                        // memory maps; achievements are impossible on that core.
                        // Snes9x is the compatible SNES alternative.
                        "SNES core has no achievement RAM; use Snes9x"
                    } else {
                        "Core does not expose achievement RAM"
                    },
                ));
                game.warned_gap = true;
            }
        } else {
            let earned = if same_console(frame.console, game.console) {
                game.runtime.frame(&frame.ram, &frame.valid, frame.console).to_vec()
            } else {
                // ROM with an incompatible RA console ID: no false awards.
                game.runtime.clear_indicators();
                Vec::new()
            };
            for id in earned {
                let unlock = Unlock {
                    id,
                    hash: game.hash.clone(),
                    earned_at: frame.earned_at,
                    synced: false,
                };
                if let Some(achievement) = game.achievements.get(&id) {
                    let notice = Notice {
                        badge: badges::path(&store.lock().unwrap().dir, &achievement.badge),
                        generation: game.generation,
                        title: format!("{} (+{})", achievement.title, achievement.points),
                        detail: achievement.description.clone(),
                        kind: NoticeKind::Earned,
                        award_id: Some(id),
                    };
                    match store.lock().unwrap().record(unlock.clone()) {
                        Ok(true) => {
                            log(&format!("unlock {id} earned"));
                            let _ = notices.send(notice);
                            game.left.remove(&id);
                            if game.left.is_empty() {
                                if let Some((title, icon, total)) = game.completion.take() {
                                    log("game completed");
                                    let _ = notices.send(Notice {
                                        badge: icon,
                                        generation: game.generation,
                                        title,
                                        detail: format!("All {total} achievements unlocked"),
                                        kind: NoticeKind::Completed,
                                        award_id: None,
                                    });
                                }
                            }
                        }
                        Ok(false) => {}
                        Err(error) => {
                            let _ = notices.send(Notice::status(game.generation, &error));
                            unsaved.insert(id, (unlock, notice));
                        }
                    }
                }
                game.runtime.deactivate(id);
            }
        }
    }
    let _ = frame.recycle.try_send(frame.ram);
}

fn retry_unsaved(
    unsaved: &mut BTreeMap<u32, (Unlock, Notice)>,
    store: &Arc<Mutex<Store>>,
    notices: &mpsc::Sender<Notice>,
) {
    unsaved.retain(
        |_, (unlock, notice)| match store.lock().unwrap().record(unlock.clone()) {
            Ok(true) => {
                let _ = notices.send(notice.clone());
                false
            }
            Ok(false) => false,
            Err(_) => true,
        },
    );
}

/// Canonical title from the achievement cache identified by this ROM's content hash.
/// Call on an I/O worker. This does not authenticate, send ROM data, or update the shared
/// library index. A renamed ROM can reuse the same cached identity immediately.
pub fn artwork_title(root: &std::path::Path, rom: &std::path::Path) -> Option<String> {
    let config = storage::Config::read(&root.join("Config/retroachievements.toml")).ok()?;
    if !config.enabled || config.username.is_empty() {
        return None;
    }
    let account = format!("{:x}", md5::compute(config.username.to_lowercase()));
    let dir = root.join("Saves/RetroAchievements").join(account);
    let hash = library::content_hash(rom).ok()?;
    let (game, _): (storage::Game, std::collections::BTreeSet<u32>) =
        storage::read(&dir.join(format!("{hash}.json"))).ok()?;
    (supported_console(game.console)
        && game.id != 0
        && !game.title.trim().is_empty()
        && !game.title.starts_with("Unsupported Game Version"))
    .then_some(game.title)
}
