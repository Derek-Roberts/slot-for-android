use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default)]
struct RawIndicators {
    challenge_count: u32,
    challenges: [u32; 6],
    progress_id: u32,
    progress: [u8; 32],
    valid: u32,
}

unsafe extern "C" {
    fn rc_runtime_alloc() -> *mut c_void;
    fn rc_runtime_destroy(runtime: *mut c_void);
    fn rc_runtime_activate_achievement(
        runtime: *mut c_void,
        id: u32,
        definition: *const c_char,
        lua: *mut c_void,
        funcs: c_int,
    ) -> c_int;
    fn rc_runtime_deactivate_achievement(runtime: *mut c_void, id: u32);
    fn rc_runtime_reset(runtime: *mut c_void);
    fn rc_runtime_activate_richpresence(
        runtime: *mut c_void,
        script: *const c_char,
        lua: *mut c_void,
        funcs: c_int,
    ) -> c_int;
    fn slot_ra_frame(
        runtime: *mut c_void,
        ram: *const u8,
        valid: *const usize,
        coverage: *const u8,
        coverage_len: usize,
        console: u32,
        earned: *mut u32,
        capacity: usize,
        presence: *mut c_char,
        presence_size: usize,
        indicators: *mut RawIndicators,
    ) -> usize;
}

pub(crate) struct Runtime {
    ptr: NonNull<c_void>,
    earned: Vec<u32>,
    presence: [u8; 1024],
    script: String,
    indicators: RawIndicators,
    progress: Option<(u32, String, Instant)>,
}

impl Runtime {
    pub fn new() -> Option<Self> {
        Some(Self {
            ptr: NonNull::new(unsafe { rc_runtime_alloc() })?,
            earned: Vec::new(),
            presence: [0; 1024],
            script: String::new(),
            indicators: RawIndicators::default(),
            progress: None,
        })
    }

    pub fn activate(&mut self, id: u32, definition: &str) -> bool {
        let Ok(definition) = CString::new(definition) else {
            return false;
        };
        let result = unsafe {
            rc_runtime_activate_achievement(
                self.ptr.as_ptr(),
                id,
                definition.as_ptr(),
                std::ptr::null_mut(),
                0,
            )
        };
        if result == 0 {
            self.earned.push(0);
        }
        result == 0
    }

    pub fn activate_presence(&mut self, script: &str) -> bool {
        if !script.is_empty() && script == self.script {
            return true;
        }
        self.presence.fill(0);
        let activate = |script: &str| {
            let Ok(script) = CString::new(script) else {
                return false;
            };
            unsafe {
                rc_runtime_activate_richpresence(
                    self.ptr.as_ptr(),
                    script.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                ) == 0
            }
        };
        if activate(script) {
            self.script = script.into();
            true
        } else {
            // A failed replacement must not continue reporting the previous script.
            activate("Display:\n ");
            self.script.clear();
            false
        }
    }

    pub fn presence(&self) -> String {
        let len = self
            .presence
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(self.presence.len());
        String::from_utf8_lossy(&self.presence[..len])
            .trim()
            .to_owned()
    }

    pub fn deactivate(&mut self, id: u32) {
        unsafe {
            rc_runtime_deactivate_achievement(self.ptr.as_ptr(), id);
        }
        for item in &mut self.indicators.challenges {
            if *item == id { *item = 0; }
        }
        if self.progress.as_ref().is_some_and(|p| p.0 == id) { self.progress = None; }
    }

    pub fn clear_indicators(&mut self) {
        self.indicators = RawIndicators::default();
        self.progress = None;
    }

    pub fn reset(&mut self) {
        unsafe { rc_runtime_reset(self.ptr.as_ptr()); }
        self.clear_indicators();
    }

    pub fn challenges(&self) -> impl Iterator<Item = u32> + '_ {
        self.indicators.challenges[..(self.indicators.challenge_count as usize).min(6)]
            .iter().copied().filter(|id| *id != 0)
    }

    pub fn measured(&self) -> Option<(u32, &str)> {
        self.progress.as_ref().filter(|p| p.2.elapsed() < Duration::from_secs(2))
            .map(|p| (p.0, p.1.as_str()))
    }

    pub fn frame(&mut self, ram: &[u8], valid: &[usize; 3], console: u32) -> &[u32] {
        let ram_len = crate::ram_size(console);
        let cov_len = crate::coverage_size(console);
        assert!(ram.len() >= ram_len + cov_len);
        assert!(crate::supported_console(console));
        if console == 5 {
            assert!(valid[0] <= 0x8000 && valid[1] <= 0x40000 && valid[2] <= 0x10000);
        }
        let count = unsafe {
            slot_ra_frame(
                self.ptr.as_ptr(),
                ram.as_ptr(),
                valid.as_ptr(),
                ram[ram_len..].as_ptr(),
                cov_len,
                console,
                self.earned.as_mut_ptr(),
                self.earned.len(),
                self.presence.as_mut_ptr().cast(),
                self.presence.len(),
                &mut self.indicators,
            )
        };
        if self.indicators.valid == 0 {
            self.clear_indicators();
        } else if self.indicators.progress_id != 0 {
            let end = self.indicators.progress.iter().position(|&b| b == 0).unwrap_or(32);
            if let Ok(value) = std::str::from_utf8(&self.indicators.progress[..end]) {
                if !value.is_empty() {
                    let id = self.indicators.progress_id;
                    if !self.progress.as_ref().is_some_and(|p| p.0 == id && p.1 == value && p.2.elapsed() < Duration::from_secs(2)) {
                        self.progress = Some((id, value.to_owned(), Instant::now()));
                    }
                }
            }
        }
        &self.earned[..count]
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            rc_runtime_destroy(self.ptr.as_ptr());
        }
    }
}
