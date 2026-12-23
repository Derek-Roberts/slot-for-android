//! The player's own shaders (3.2.3): libretro GLSL files (.glsl) and
//! presets (.glslp) dropped in the slot. folder's Shaders/CRT (the home
//! consoles) and Shaders/LCD (the handhelds), listed after slot.'s own in
//! each system's Shader row, in the order of the folder's list.txt.
//!
//! A preset reads its passes and textures from the same folder or below,
//! never above. A shader that doesn't compile is turned off for the game
//! with a message; one that stopped slot. while it was being built is put
//! aside until its file changes.

use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::SystemTime};
use slot_gfx::{Scale, ScaleKind, UserLut, UserPass, UserShader, Wrap};
use slot_store::Platform;
use crate::settings::Shader;

/// The top folder in slot.'s files and in the slot. folder.
pub const DIR: &str = "Shaders";
pub const CRT: &str = "CRT";
pub const LCD: &str = "LCD";

/// The most passes, textures and source a preset may have.
const MAX_PASSES: usize = 32;
const MAX_LUTS: usize = 16;
const MAX_SOURCE: u64 = 1 << 20;
const MAX_LUT_SIDE: u32 = 4096;
const MAX_REFERENCES: usize = 8;

/// Where a system's shaders are: CRT for the home consoles, LCD for the
/// handhelds; none for Pokemon mini (PokeMini draws its own LCD).
pub fn family(platform: Platform) -> Option<&'static str> {
    use Platform::*;
    match platform {
        Nes | Snes | Md | Sms | Pce | NeoGeo | Psx => Some(CRT),
        Gb | Gbc | Gba | Gg | Ngp | Ws | Lynx | Pico8 => Some(LCD),
        Pokemini | Android => None,
    }
}

/// One of the player's shaders.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its file name, as saved and in list.txt.
    pub name: String,
    /// Shown in the menus: the name without its extension.
    pub label: String,
    pub path: PathBuf,
}

impl Entry {
    pub fn id(&self) -> u32 { crate::custom_overlay::id(&self.name) }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice { Ours(Shader), Theirs(Entry) }

#[derive(Default)]
struct Registry {
    lists: Vec<(&'static str, Vec<Entry>)>,
    orders: Vec<(&'static str, Vec<String>)>,
    /// Built presets, per file version.
    built: HashMap<PathBuf, (Option<SystemTime>, u64, Arc<UserShader>)>,
}

impl Registry {
    fn list(&self, family: &str) -> Option<&Vec<Entry>> {
        self.lists.iter().find(|(f, _)| *f == family).map(|(_, l)| l)
    }
    fn order(&self, family: &str) -> Option<&Vec<String>> {
        self.orders.iter().find(|(f, _)| *f == family).map(|(_, l)| l)
    }
}

#[cfg(not(test))]
static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

#[cfg(not(test))]
fn with<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Registry::default))
}

// Each test its own folders: the tests run side by side.
#[cfg(test)]
thread_local! {
    static REGISTRY: std::cell::RefCell<Registry> = std::cell::RefCell::new(Registry::default());
}

#[cfg(test)]
fn with<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    REGISTRY.with(|r| f(&mut r.borrow_mut()))
}

const LIST_HELP: &str = "# slot.: these shaders, in the order the menus show them (OFF always first).\n\
# Each system shows the ones it can use. Move a line to move it.\n\
# Move it under HIDDEN: to hide it, back up to show it again.\n\
# New shaders are added at the end of the shown ones.\n\n";

/// slot.'s own shaders a family's systems use, each name once, in their
/// menus' order.
fn ours_names(family: &str) -> Vec<&'static str> {
    let lists: &[&[Shader]] = if family == CRT { &[&Shader::HOME] }
        else { &[&Shader::GBA, &Shader::DMG, &Shader::GBC, &Shader::LCD] };
    let mut out: Vec<&'static str> = Vec::new();
    for shader in lists.iter().flat_map(|l| l.iter()) {
        let name = shader.list_name();
        if *shader != Shader::Off && !out.contains(&name) { out.push(name); }
    }
    out
}

fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// The shaders in a family folder: the .glsl and .glslp files at its top,
/// and the .glslp presets one folder down (a folder copied from
/// RetroArch's shaders, such as crt/), named with their folder. Passes
/// and textures may sit anywhere below.
pub fn scan(dir: &Path) -> Vec<Entry> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    let entry = |path: PathBuf, folder: Option<&str>| -> Option<Entry> {
        let file = path.file_name()?.to_str()?.to_owned();
        let stem = path.file_stem()?.to_str()?.to_owned();
        let name = match folder { Some(f) => format!("{f}/{file}"), None => file };
        // With its folder, as the SELECT pill: crt/crt-pi beside slot.'s crt-pi.
        let label = match folder { Some(f) => format!("{f}/{stem}"), None => stem };
        Some(Entry { name, label, path })
    };
    for path in read.flatten().map(|e| e.path()) {
        let hidden = path.file_name().and_then(|n| n.to_str()).is_none_or(|n| n.starts_with('.'));
        if hidden { continue; }
        if path.is_file() && matches!(ext_of(&path).as_str(), "glsl" | "glslp") {
            out.extend(entry(path, None));
        } else if path.is_dir() {
            let Some(folder) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
            let Ok(inner) = fs::read_dir(&path) else { continue };
            for file in inner.flatten().map(|e| e.path()) {
                if file.is_file() && ext_of(&file) == "glslp" {
                    out.extend(entry(file, Some(&folder)));
                }
            }
        }
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

/// Looks at the folders again (after the slot. folder's sync), brings each
/// list.txt up to date, and answers the shader that stopped slot. while
/// it was being built, if one did (put aside until its file changes).
pub fn refresh(root: &Path) -> Option<String> {
    let mut lists = Vec::new();
    let mut orders = Vec::new();
    for family in [CRT, LCD] {
        let dir = root.join(DIR).join(family);
        let list = scan(&dir);
        if root.join(DIR).is_dir() {
            let theirs: Vec<String> = list.iter().map(|e| e.name.clone()).collect();
            if let Some(order) = crate::custom_overlay::sync_list_with(&dir, LIST_HELP, ours_names(family), &theirs) {
                orders.push((family, order));
            }
        }
        if !list.is_empty() { lists.push((family, list)); }
    }
    with(|r| {
        r.lists = lists;
        r.orders = orders;
        r.built.clear();
    });
    crash_check(root)
}

pub fn entries(family: &str) -> Vec<Entry> {
    with(|r| r.list(family).cloned().unwrap_or_default())
}

#[cfg(test)]
pub fn has_any(platform: Platform) -> bool {
    family(platform).is_some_and(|f| with(|r| r.list(f).is_some_and(|l| !l.is_empty())))
}

pub fn find(platform: Platform, name: &str) -> Option<Entry> {
    let family = family(platform)?;
    with(|r| r.list(family)?.iter().find(|e| e.name.eq_ignore_ascii_case(name)).cloned())
}

pub fn find_id(platform: Platform, wanted: u32) -> Option<Entry> {
    let family = family(platform)?;
    with(|r| r.list(family)?.iter().find(|e| e.id() == wanted).cloned())
}

#[cfg(test)]
pub fn set_for_tests(family: &'static str, list: Vec<Entry>, order: Option<Vec<String>>) {
    with(|r| {
        r.lists.retain(|(f, _)| *f != family);
        r.orders.retain(|(f, _)| *f != family);
        r.lists.push((family, list));
        if let Some(order) = order { r.orders.push((family, order)); }
    });
}

/// A system's choices after OFF: slot.'s own (`ours`, its menu's list)
/// and the player's, in list.txt's order; without one, ours then theirs.
pub fn ordered(platform: Platform, ours: &[Shader]) -> Vec<Choice> {
    let ours: Vec<Shader> = ours.iter().copied().filter(|s| *s != Shader::Off).collect();
    let Some(family) = family(platform) else { return ours.into_iter().map(Choice::Ours).collect() };
    let (theirs, order) = with(|r| (r.list(family).cloned().unwrap_or_default(), r.order(family).cloned()));
    let Some(order) = order else {
        return ours.into_iter().map(Choice::Ours).chain(theirs.into_iter().map(Choice::Theirs)).collect();
    };
    let mut out: Vec<Choice> = Vec::new();
    for line in &order {
        let found = ours.iter().find(|s| s.list_name().eq_ignore_ascii_case(line)).map(|s| Choice::Ours(*s))
            .or_else(|| theirs.iter().find(|e| e.name.eq_ignore_ascii_case(line)).map(|e| Choice::Theirs(e.clone())));
        if let Some(choice) = found {
            if !out.contains(&choice) { out.push(choice); }
        }
    }
    out
}

/// A choice that list.txt now hides gives way to the first shown one
/// (OFF when none is). A player's shader merely gone stays chosen (it
/// may come back with the slot. folder); OFF is never hidden.
pub fn fix_hidden(settings: &mut crate::settings::Settings, platform: Platform) {
    let Some(family) = family(platform) else { return };
    if with(|r| r.order(family).is_none()) { return; }
    let ours = Shader::list_for(platform);
    let choices = ordered(platform, ours);
    if let Some(name) = settings.custom_shader_for(platform).map(str::to_owned) {
        let present = find(platform, &name).is_some();
        let kept = choices.iter().any(|c| matches!(c, Choice::Theirs(e) if e.name.eq_ignore_ascii_case(&name)));
        if !present || kept { return; }
        settings.set_custom_shader_for(platform, None);
    } else {
        let shader = settings.shader_for(platform);
        if shader == Shader::Off || choices.contains(&Choice::Ours(shader)) { return; }
    }
    match choices.first() {
        Some(Choice::Ours(shader)) => settings.set_shader_for(platform, *shader),
        Some(Choice::Theirs(entry)) => settings.set_custom_shader_for(platform, Some(entry.name.clone())),
        None => settings.set_shader_for(platform, Shader::Off),
    }
}

// --- Crash guard ---------------------------------------------------------

const TRYING: &str = "Config/shader-trying.txt";
const BROKEN: &str = "Config/shaders-broken.txt";

fn stamp(path: &Path) -> String {
    let meta = fs::metadata(path).ok();
    let secs = meta.as_ref().and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{}\t{secs}\t{}", path.display(), meta.map_or(0, |m| m.len()))
}

/// Before a shader is built: if slot. stops now, the next start knows.
pub fn trying(root: &Path, entry: &Entry) {
    let path = root.join(TRYING);
    if let Some(dir) = path.parent() { let _ = fs::create_dir_all(dir); }
    let _ = slot_store::atomic_write(&path, format!("{}\n{}\n", entry.name, stamp(&entry.path)).as_bytes());
}

/// The shader built and drew: no longer a suspect.
pub fn tried(root: &Path) {
    let _ = fs::remove_file(root.join(TRYING));
}

#[cfg(test)]
pub fn is_trying(root: &Path) -> bool {
    root.join(TRYING).is_file()
}

/// A start after a shader stopped slot.: that file version put aside, its
/// name answered.
fn crash_check(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join(TRYING)).ok()?;
    tried(root);
    let mut lines = text.lines();
    let name = lines.next()?.to_owned();
    let version = lines.next()?.to_owned();
    let mut broken = fs::read_to_string(root.join(BROKEN)).unwrap_or_default();
    if !broken.lines().any(|l| l == version) {
        broken.push_str(&version);
        broken.push('\n');
        let _ = slot_store::atomic_write(&root.join(BROKEN), broken.as_bytes());
    }
    Some(name)
}

fn put_aside(root: &Path, entry: &Entry) -> bool {
    let version = stamp(&entry.path);
    fs::read_to_string(root.join(BROKEN)).is_ok_and(|t| t.lines().any(|l| l == version))
}

// --- Loading -------------------------------------------------------------

/// The shader built from its file (kept until the file changes), or why
/// it can't be.
pub fn load(root: &Path, entry: &Entry) -> Result<Arc<UserShader>, String> {
    if put_aside(root, entry) {
        return Err("it stopped slot. last time".into());
    }
    let meta = fs::metadata(&entry.path).map_err(|_| "its file is gone".to_owned())?;
    let version = (meta.modified().ok(), meta.len());
    if let Some(shader) = with(|r| r.built.get(&entry.path)
        .filter(|(at, len, _)| (*at, *len) == version).map(|(_, _, s)| s.clone())) {
        return Ok(shader);
    }
    // The family folder: a preset one folder down may read beside it.
    let parent = entry.path.parent().ok_or("no folder")?;
    let folder = if entry.name.contains('/') { parent.parent().unwrap_or(parent) } else { parent };
    let shader = Arc::new(build(folder, &entry.path)?);
    with(|r| r.built.insert(entry.path.clone(), (version.0, version.1, shader.clone())));
    Ok(shader)
}

/// A file a preset names, if it lies in `folder` or below.
fn inside(folder: &Path, base: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim().trim_matches('"').replace('\\', "/");
    if name.is_empty() { return Err("a file name is empty".into()); }
    let wanted = base.join(&name);
    let real = wanted.canonicalize().map_err(|_| format!("{name} is missing"))?;
    let top = folder.canonicalize().map_err(|_| "no folder".to_owned())?;
    if !real.starts_with(&top) {
        return Err(format!("{name} is outside the shader folder"));
    }
    Ok(real)
}

fn read_source(path: &Path) -> Result<String, String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_owned();
    match ext_of(path).as_str() {
        "slang" | "slangp" => return Err(format!("{name}: slang shaders aren't supported, GLSL only")),
        "cg" | "cgp" => return Err(format!("{name}: Cg shaders aren't supported, GLSL only")),
        _ => {}
    }
    let len = fs::metadata(path).map_err(|_| format!("{name} is missing"))?.len();
    if len > MAX_SOURCE { return Err(format!("{name} is too big")); }
    let bytes = fs::read(path).map_err(|_| format!("{name} can't be read"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A .glsl alone (one pass at the screen's size) or a .glslp preset.
fn build(folder: &Path, path: &Path) -> Result<UserShader, String> {
    if ext_of(path) == "glsl" {
        let source = read_source(path)?;
        return Ok(UserShader { passes: vec![UserPass { source, ..Default::default() }], ..Default::default() });
    }
    let values = preset_values(folder, path, 0)?;
    preset(folder, &values)
}

/// A preset's key = value lines, a #reference's first (its values under
/// the file's own), each with the folder its paths start from.
type Values = Vec<(String, (String, PathBuf))>;

fn preset_values(folder: &Path, path: &Path, depth: usize) -> Result<Values, String> {
    if depth > MAX_REFERENCES { return Err("too many #reference".into()); }
    let text = read_source(path)?;
    let base = path.parent().unwrap_or(folder).to_path_buf();
    let mut values: Values = Vec::new();
    let set = |values: &mut Values, key: String, value: (String, PathBuf)| {
        match values.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => values.push((key, value)),
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("#reference") {
            let file = inside(folder, &base, rest.trim())?;
            for (key, value) in preset_values(folder, &file, depth + 1)? {
                set(&mut values, key, value);
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") { continue; }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        // A comment after an unquoted value.
        let value = if value.starts_with('"') {
            value[1..].split('"').next().unwrap_or("")
        } else {
            value.split('#').next().unwrap_or("").trim()
        };
        set(&mut values, key.trim().to_owned(), (value.to_owned(), base.clone()));
    }
    Ok(values)
}

fn flag(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn scale_kind(value: Option<&str>) -> Option<ScaleKind> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "source" => Some(ScaleKind::Source),
        "viewport" => Some(ScaleKind::Viewport),
        "absolute" => Some(ScaleKind::Absolute),
        _ => None,
    }
}

fn preset(folder: &Path, values: &Values) -> Result<UserShader, String> {
    let get = |key: &str| values.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let text = |key: &str| get(key).map(|(v, _)| v.as_str());
    let count: usize = text("shaders").and_then(|v| v.trim().parse().ok())
        .ok_or("the preset has no shaders = line")?;
    if count == 0 || count > MAX_PASSES { return Err(format!("{count} passes")); }
    let mut passes = Vec::with_capacity(count);
    for i in 0..count {
        let (name, base) = get(&format!("shader{i}")).ok_or(format!("shader{i} is missing"))?;
        let source = read_source(&inside(folder, base, name)?)?;
        let kind = scale_kind(text(&format!("scale_type{i}")));
        let kind_x = scale_kind(text(&format!("scale_type_x{i}"))).or(kind);
        let kind_y = scale_kind(text(&format!("scale_type_y{i}"))).or(kind);
        let factor = |key: String| text(&key).and_then(|v| v.trim().parse::<f32>().ok());
        let both = factor(format!("scale{i}"));
        let fx = factor(format!("scale_x{i}")).or(both).unwrap_or(1.0);
        let fy = factor(format!("scale_y{i}")).or(both).unwrap_or(1.0);
        let scale = match (kind_x, kind_y) {
            (None, None) => None,
            (x, y) => Some((Scale { kind: x.unwrap_or(ScaleKind::Source), factor: fx },
                            Scale { kind: y.unwrap_or(ScaleKind::Source), factor: fy })),
        };
        passes.push(UserPass {
            source,
            linear: flag(text(&format!("filter_linear{i}"))),
            wrap: text(&format!("wrap_mode{i}")).map(Wrap::parse).unwrap_or_default(),
            scale,
            float: flag(text(&format!("float_framebuffer{i}"))) == Some(true),
            srgb: flag(text(&format!("srgb_framebuffer{i}"))) == Some(true),
            alias: text(&format!("alias{i}")).map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned),
            mipmap: flag(text(&format!("mipmap_input{i}"))) == Some(true),
            frame_count_mod: text(&format!("frame_count_mod{i}")).and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        });
    }
    let mut luts = Vec::new();
    for name in text("textures").unwrap_or("").split(';').map(str::trim).filter(|n| !n.is_empty()) {
        if luts.len() == MAX_LUTS { return Err("too many textures".into()); }
        let (file, base) = get(name).ok_or(format!("texture {name} has no file"))?;
        let path = inside(folder, base, file)?;
        let bytes = fs::read(&path).map_err(|_| format!("{file} can't be read"))?;
        let (rgba, w, h) = slot_ui::decode_png(&bytes).ok_or(format!("{file} isn't a PNG slot. can read"))?;
        if w > MAX_LUT_SIDE || h > MAX_LUT_SIDE { return Err(format!("{file} is too big")); }
        luts.push(UserLut {
            name: name.to_owned(),
            size: (w, h),
            rgba,
            linear: flag(text(&format!("{name}_linear"))) == Some(true),
            wrap: text(&format!("{name}_wrap_mode")).map(Wrap::parse).unwrap_or_default(),
            mipmap: flag(text(&format!("{name}_mipmap"))) == Some(true),
        });
    }
    // Values for the passes' #pragma parameters, listed or not.
    let mut names: Vec<String> = text("parameters").unwrap_or("").split(';')
        .map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect();
    for pass in &passes {
        for (name, _) in slot_gfx::pragma_parameters(&pass.source) {
            if !names.contains(&name) { names.push(name); }
        }
    }
    let parameters = names.into_iter()
        .filter_map(|n| Some((n.clone(), text(&n)?.trim().parse::<f32>().ok()?)))
        .collect();
    Ok(UserShader { passes, luts, parameters, final_linear: flag(text(&format!("filter_linear{count}"))) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn families_follow_the_systems() {
        assert_eq!(family(Platform::Snes), Some(CRT));
        assert_eq!(family(Platform::Pce), Some(CRT));
        assert_eq!(family(Platform::Gbc), Some(LCD));
        assert_eq!(family(Platform::Pico8), Some(LCD));
        assert_eq!(family(Platform::Pokemini), None);
        // Each name once in the LCD list, OFF never.
        let lcd = ours_names(LCD);
        assert!(lcd.contains(&"AGB-001") && lcd.contains(&"Dot Matrix Color") && !lcd.contains(&"OFF"));
        assert_eq!(lcd.iter().filter(|n| **n == "Simpletex").count(), 1);
        assert_eq!(ours_names(CRT)[0], "zfast-crt");
    }

    #[test]
    fn a_preset_is_read_as_retroarch_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let crt = dir.path().join("Shaders/CRT");
        write(&crt.join("shaders/a.glsl"), "#pragma parameter MASK \"Mask\" 0.3 0.0 1.0 0.1\nvoid main(){}\n");
        write(&crt.join("shaders/b.glsl"), "void main(){}\n");
        let mut lut = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut lut, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[255u8; 2 * 2 * 4]).unwrap();
        }
        fs::create_dir_all(crt.join("luts")).unwrap();
        fs::write(crt.join("luts/mask.png"), lut).unwrap();
        write(&crt.join("base.glslp"), "shaders = 2\nshader0 = shaders/a.glsl\nshader1 = shaders/b.glsl\n\
            filter_linear0 = true\nscale_type0 = source\nscale0 = 2.0\nalias0 = \"FIRST\"\n\
            scale_type_x1 = viewport\nscale_x1 = 1.0\nscale_type_y1 = absolute\nscale_y1 = 240\n\
            filter_linear2 = true\nwrap_mode1 = repeat\nfloat_framebuffer0 = true\n\
            textures = \"MASKTEX\"\nMASKTEX = luts/mask.png\nMASKTEX_linear = true\n\
            parameters = \"MASK\"\nMASK = 0.8 # stronger\n");
        // A preset over another (#reference), changing one value.
        write(&crt.join("mine.glslp"), "#reference \"base.glslp\"\nMASK = 0.5\n");
        let shader = build(&crt, &crt.join("mine.glslp")).unwrap();
        assert_eq!(shader.passes.len(), 2);
        let (a, b) = (&shader.passes[0], &shader.passes[1]);
        assert_eq!(a.linear, Some(true));
        assert_eq!(a.scale, Some((Scale { kind: ScaleKind::Source, factor: 2.0 }, Scale { kind: ScaleKind::Source, factor: 2.0 })));
        assert_eq!(a.alias.as_deref(), Some("FIRST"));
        assert!(a.float && !a.srgb);
        assert_eq!(b.scale, Some((Scale { kind: ScaleKind::Viewport, factor: 1.0 }, Scale { kind: ScaleKind::Absolute, factor: 240.0 })));
        assert_eq!(b.wrap, Wrap::Repeat);
        assert_eq!(b.linear, None);
        assert_eq!(shader.final_linear, Some(true));
        assert_eq!(shader.luts.len(), 1);
        assert_eq!((shader.luts[0].name.as_str(), shader.luts[0].size, shader.luts[0].linear), ("MASKTEX", (2, 2), true));
        assert_eq!(shader.parameters, vec![("MASK".to_owned(), 0.5)]);
        // A .glsl alone: one pass at the screen's size.
        let one = build(&crt, &crt.join("shaders/b.glsl")).unwrap();
        assert_eq!(one.passes.len(), 1);
        assert_eq!(one.passes[0].scale, None);
    }

    #[test]
    fn a_preset_stays_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let crt = dir.path().join("Shaders/CRT");
        write(&dir.path().join("secret.glsl"), "void main(){}\n");
        write(&crt.join("escape.glslp"), "shaders = 1\nshader0 = ../../secret.glsl\n");
        let err = build(&crt, &crt.join("escape.glslp")).unwrap_err();
        assert!(err.contains("outside"), "{err}");
        write(&crt.join("slang.glslp"), "shaders = 1\nshader0 = x.slang\n");
        write(&crt.join("x.slang"), "#version 450\n");
        let err = build(&crt, &crt.join("slang.glslp")).unwrap_err();
        assert!(err.contains("slang"), "{err}");
        write(&crt.join("gone.glslp"), "shaders = 1\nshader0 = nowhere.glsl\n");
        assert!(build(&crt, &crt.join("gone.glslp")).unwrap_err().contains("missing"));
    }

    #[test]
    fn the_folders_are_listed_and_ordered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let lcd = root.join("Shaders/LCD");
        write(&lcd.join("my-lcd.glslp"), "shaders = 1\nshader0 = p/x.glsl\n");
        write(&lcd.join("p/x.glsl"), "void main(){}\n");
        write(&lcd.join("readme.txt"), "not a shader");
        // A folder from RetroArch's: its presets, reading a sibling folder.
        write(&lcd.join("handheld/dot.glslp"), "shaders = 1\nshader0 = ../p/x.glsl\n");
        write(&lcd.join("handheld/shaders/pass.glsl"), "void main(){}\n");
        fs::create_dir_all(root.join("Shaders/CRT")).unwrap();
        assert_eq!(refresh(root), None);
        let list = fs::read_to_string(lcd.join("list.txt")).unwrap();
        assert!(list.contains("\nLCD3x\n") && list.contains("\nmy-lcd.glslp\n") && list.contains("HIDDEN:"));
        assert!(fs::read_to_string(root.join("Shaders/CRT/list.txt")).unwrap().contains("\ncrt-royale\n"));
        assert_eq!(entries(LCD).iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["handheld/dot.glslp", "my-lcd.glslp"]);
        let dot = find(Platform::Gb, "handheld/dot.glslp").unwrap();
        assert_eq!(dot.label, "handheld/dot");
        assert!(load(root, &dot).is_ok());
        // The Game Boy shows its own and the player's; not the GBA's own.
        let gb = ordered(Platform::Gb, Shader::list_for(Platform::Gb));
        assert!(gb.contains(&Choice::Ours(Shader::Lcd3x)) && !gb.contains(&Choice::Ours(Shader::Agb001)));
        assert!(matches!(gb.last(), Some(Choice::Theirs(e)) if e.name == "my-lcd.glslp"));
        assert!(matches!(&gb[gb.len() - 2], Choice::Theirs(e) if e.name == "handheld/dot.glslp"));
        // Hidden: gone from the menus; the choice gives way.
        fs::write(lcd.join("list.txt"), "my-lcd.glslp\nLCD3x\nHIDDEN:\nSharp Bilinear\n").unwrap();
        refresh(root);
        let gb = ordered(Platform::Gb, Shader::list_for(Platform::Gb));
        assert_eq!(gb[0], Choice::Theirs(find(Platform::Gb, "my-lcd.glslp").unwrap()));
        assert!(!gb.contains(&Choice::Ours(Shader::SharpBilinear)));
        let mut settings = crate::settings::Settings::default();
        settings.set_shader_for(Platform::Gb, Shader::SharpBilinear);
        fix_hidden(&mut settings, Platform::Gb);
        assert_eq!(settings.custom_shader_for(Platform::Gb), Some("my-lcd.glslp"));
        // The preset loads (and is kept until its file changes).
        let entry = find(Platform::Gba, "MY-LCD.glslp").unwrap();
        let first = load(root, &entry).unwrap();
        assert!(Arc::ptr_eq(&first, &load(root, &entry).unwrap()));
        // Pokemon mini has none.
        assert!(!has_any(Platform::Pokemini) && has_any(Platform::Gg));
    }

    #[test]
    fn the_shader_row_steps_through_the_players_after_slots() {
        let mine = Entry { name: "mine.glslp".into(), label: "mine".into(), path: PathBuf::from("/x/mine.glslp") };
        set_for_tests(LCD, vec![mine.clone()], None);
        let mut s = crate::settings::Settings::default();
        // The Game Boy's row (key 1): its last own shader, then the player's.
        s.set_shader_for(Platform::Gb, *Shader::DMG.last().unwrap());
        assert!(s.change(1, true));
        assert_eq!(s.custom_shader_for(Platform::Gb), Some("mine.glslp"));
        assert_eq!(s.look_shader(Platform::Gb), Shader::Off);
        // Round to OFF, and back.
        assert!(s.change(1, true));
        assert_eq!((s.custom_shader_for(Platform::Gb), s.shader_for(Platform::Gb)), (None, Shader::Off));
        assert!(s.change(1, false));
        assert_eq!(s.custom_shader_for(Platform::Gb), Some("mine.glslp"));
        // Other systems keep theirs; the Pokemon mini never has any.
        assert_eq!(s.custom_shader_for(Platform::Gbc), None);
        s.set_shader_for(Platform::Pokemini, Shader::SharpBilinear);
        assert!(s.change(crate::settings::SHADER_POKEMINI_KEY, true));
        assert_eq!((s.custom_shader_for(Platform::Pokemini), s.shader_for(Platform::Pokemini)), (None, Shader::Off));
        // A GBA Video cart keeps slot.'s own.
        s.set_custom_shader_for(Platform::Gba, Some("mine.glslp".into()));
        assert_eq!(s.as_gba_video().custom_shader_for(Platform::Gba), None);
        // Per game: the choice by number, OFF's 0 for slot.'s.
        let mut profile = crate::emulation::EmulationProfile::default();
        let mut global = crate::settings::Settings::default();
        global.set_shader_for(Platform::Gbc, Shader::Off);
        assert!(profile.change_visual_and_gameplay(&global, Platform::Gbc, 21, false));
        assert_eq!(profile.screen_custom_shader, Some(mine.id()));
        let mut view = crate::settings::Settings::default();
        profile.apply_visual_and_gameplay(&mut view, Platform::Gbc);
        assert_eq!(view.custom_shader_for(Platform::Gbc), Some("mine.glslp"));
    }

    /// RetroArch's own presets through slot.'s chain on Mesa's OpenGL ES 3:
    /// SHADER_SWEEP=<glsl-shaders checkout>/<folder> cargo test ... -- --ignored
    #[cfg(all(target_os = "linux", feature = "runtime-tests"))]
    #[test]
    #[ignore]
    fn sweep_retroarch_presets() {
        let Ok(dir) = std::env::var("SHADER_SWEEP") else { return };
        let dir = PathBuf::from(dir);
        let repo = dir.parent().unwrap().to_path_buf();
        let surface = slot_gfx::TestEgl::new_es();
        let mut gpu = slot_gfx::Compositor::new(&surface).unwrap();
        gpu.fit((960, 640));
        gpu.set_game_fit(slot_gfx::Fit::Aspect(4.0 / 3.0));
        // Quarters red, green, blue, white, with a fine checker (B,G,R,X).
        let frame: Vec<u8> = (0..256 * 224).flat_map(|i| {
            let (x, y) = (i % 256, i / 256);
            let c: [u8; 3] = match (x < 128, y < 112) {
                (true, true) => [220, 30, 30], (false, true) => [30, 220, 30],
                (true, false) => [30, 30, 220], (false, false) => [230, 230, 230],
            };
            let k = if (x / 8 + y / 8) % 2 == 0 { 1.0 } else { 0.6 };
            [(c[2] as f32 * k) as u8, (c[1] as f32 * k) as u8, (c[0] as f32 * k) as u8, 0]
        }).collect();
        let mut presets: Vec<PathBuf> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path())
            .filter(|p| ext_of(p) == "glslp").collect();
        presets.sort();
        let (mut ok, mut bad) = (0, 0);
        for preset in presets {
            let name = preset.file_name().unwrap().to_string_lossy().into_owned();
            let result = build(&repo, &preset)
                .and_then(|shader| gpu.set_user_shader(Some(Arc::new(shader))))
                .and_then(|_| {
                    for _ in 0..3 {
                        gpu.upload_game_sized(&frame, (256, 224));
                        gpu.begin_frame();
                        gpu.draw_list(&[slot_gfx::Draw::Game]);
                    }
                    if let Ok(shots) = std::env::var("SHADER_SHOTS") {
                        let _ = fs::write(format!("{shots}/{name}.rgba"), gpu.read_frame());
                    }
                    if let Some(e) = gpu.user_shader_error() { return Err(e); }
                    if !gpu.user_shader_running() { return Err("not running".into()); }
                    match gpu.gl_error() { 0 => Ok(()), e => Err(format!("GL error {e:#x}")) }
                });
            match result {
                Ok(()) => { ok += 1; println!("OK   {name}"); }
                Err(e) => { bad += 1; let e = e.replace('\n', " "); println!("FAIL {name}: {}", &e[..e.len().min(600)]); }
            }
            let _ = gpu.set_user_shader(None);
        }
        println!("{ok} ran, {bad} didn't");
    }

    #[test]
    fn a_shader_that_stopped_slot_is_put_aside_until_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("Shaders/CRT/boom.glsl");
        write(&path, "void main(){}\n");
        refresh(root);
        let entry = find(Platform::Nes, "boom.glsl").unwrap();
        trying(root, &entry);
        // slot. stopped here; the next start:
        assert_eq!(refresh(root).as_deref(), Some("boom.glsl"));
        assert!(!is_trying(root));
        assert!(load(root, &entry).unwrap_err().contains("stopped"));
        // The player changes the file: tried again.
        std::thread::sleep(std::time::Duration::from_millis(20));
        write(&path, "void main(){ }\n// fixed\n");
        assert!(load(root, &entry).is_ok());
    }
}
