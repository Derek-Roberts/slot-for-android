#!/usr/bin/env python3
"""Build slot.'s label set for every system it plays carts of, ahead of time.

The same idea as slot.'s own art set for the Game Boy family (cart-studio-web's
tools/harvest.py, which this follows): ScreenScraper is asked once, here, for every dump
No-Intro lists, and the images land in a folder served as static files. The app then looks a
cart up by its CRC32 in an index instead of querying ScreenScraper itself, one request at a
time, on a developer quota every slot. user shares.

The app keeps deciding which label a cart wears (HomeCartLabels.pick, from the shell it is
drawn in) and keeps processing it (the whole scan, or the label cut out of the front render).
So this stores ScreenScraper's images pixel for pixel (a PNG as lossless WebP only when decoding
it back gives every pixel unchanged), and for every dump enough of them that
pick() over the stored set always answers what it would over ScreenScraper's full list:
per region family (us, wor, Europe, jp, ss) the first scan in the app's own order, else the
first front render. `select` holds that rule and test_harvest.py proves the equivalence
against a port of the Kotlin pick.

Files are named by their SHA-1, so the revisions and alternate dumps of one game share them.
Each platform gets an index, <out>/<PLATFORM>.json: CRC32 -> [[type, region, file], ...],
an empty list for a dump ScreenScraper has no label for, <PLATFORM>.names.json: CRC32 -> dat
name for every dump with art, which Cart Studio searches (Another game…), and
<PLATFORM>.titles.json: CRC32 -> the game's other titles on ScreenScraper ("Antarctic Adventure"
for "Kekkyoku Nankyoku Daibouken"), which the app's name match also reads.

ScreenScraper's quota is per account, per minute and per day. This reads the account's own
limits, paces to them and stops when the day's allowance is spent; a later run skips every
dump already in the index, so a full set is built across as many days as it needs.

    SS_DEVID=... SS_DEVPASSWORD=... [SS_SSID=... SS_SSPASSWORD=...] \\
        tools/home-art/harvest.py --platform SNES --out ../slot-art --limit 40

Images are ScreenScraper's (CC BY-NC-SA 4.0); names and CRCs come from libretro-database
(CC BY-SA 4.0). A published set has to carry both attributions.
"""

import argparse
import hashlib
import json
import os
import re
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

API = 'https://api.screenscraper.fr/api2'
LIBRETRO = 'https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/no-intro/'
# libretro's own dats, where the Neo Geo one lives (each game's MAME set name and .neo file).
LIBRETRO_DAT = 'https://raw.githubusercontent.com/libretro/libretro-database/master/dat/'

LIBRETRO_HACKS = 'https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/hacks/'
LIBRETRO_HOMEBREW = 'https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/homebrew/'
LIBRETRO_SERIAL = 'https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/serial/'

# Game Boy Advance Video carts: No-Intro keeps them in a dat of their own that libretro doesn't
# carry. Their CRCs come from libretro's serial dat (AGB-M... serials) and from ScreenScraper's
# search, asked these words; the list found is kept VIDEO_DAYS days in .state/GBA.video.json.
VIDEO = re.compile(r'(game ?boy advance|gba)[ -]?video', re.I)
VIDEO_SEARCH = (
    'Game Boy Advance Video', 'GBA Video', 'Cartoon Network', 'Nicktoons', 'SpongeBob', 'Pokemon',
    'Disney Channel', 'Shrek', 'Shark Tale', 'Dora the Explorer', 'Sonic X', 'Yu-Gi-Oh',
    'Dragon Ball GT', 'Fairly OddParents', 'Jimmy Neutron', 'Strawberry Shortcake', 'Proud Family',
    'Teenage Mutant Ninja Turtles', 'Super Robot Monkey Team', 'All Grown Up', 'Kids Next Door',
)
VIDEO_DAYS = 28

# slot.'s platform names, libretro's dat for each, and ScreenScraper's system id
# (HomeCartLabels.systemId for the home consoles). The ids are checked against ScreenScraper's
# live list at start.
PLATFORMS = {
    'GB': 'Nintendo - Game Boy',
    'GBC': 'Nintendo - Game Boy Color',
    'GBA': 'Nintendo - Game Boy Advance',
    'NES': 'Nintendo - Nintendo Entertainment System',
    'SNES': 'Nintendo - Super Nintendo Entertainment System',
    'MD': 'Sega - Mega Drive - Genesis',
    # slot. 3.0's systems.
    'NGP': 'SNK - Neo Geo Pocket',
    'NGPC': 'SNK - Neo Geo Pocket Color',
    'WS': 'Bandai - WonderSwan',
    'WSC': 'Bandai - WonderSwan Color',
    'GG': 'Sega - Game Gear',
    'SMS': 'Sega - Master System - Mark III',
    'LYNX': 'Atari - Lynx',
    'POKEMINI': 'Nintendo - Pokemon Mini',
    # PC Engine HuCards (PC Engine, TurboGrafx-16, SuperGrafx in EXTRA_DATS) and Neo Geo AES.
    'PCE': 'NEC - PC Engine - TurboGrafx 16',
    'NEOGEO': 'SNK - Neo Geo',
    # Sega 32X, and the Nintendo 64 by the CRC32 of its big-endian .z64 form.
    '32X': 'Sega - 32X',
    'N64': 'Nintendo - Nintendo 64',
}
SS_SYSTEM = {'GB': 9, 'GBC': 10, 'GBA': 12, 'NES': 3, 'SNES': 4, 'MD': 1,
             'NGP': 25, 'NGPC': 82, 'WS': 45, 'WSC': 46, 'GG': 21, 'SMS': 2, 'LYNX': 28,
             'POKEMINI': 211, 'PICO8': 234, 'PCE': 31, 'NEOGEO': 142, 'PSX': 57,
             '32X': 19, 'N64': 14}
# More No-Intro dats a platform's index takes in, each with its own ScreenScraper system and
# file extension: the SuperGrafx's few cards share the PC Engine's shelf.
EXTRA_DATS = {'PCE': (('NEC - PC Engine SuperGrafx', 105, '.sgx'),)}
# Where a platform's main dat lives, when not in libretro's No-Intro folder.
DAT_BASE = {'NEOGEO': LIBRETRO_DAT}
# Platforms indexed by the game's set name (mslug for mslug.zip or mslug.neo) instead of a
# CRC32: an arcade set is many roms, so ScreenScraper knows it by its file name.
BY_SET = {'NEOGEO'}
SS_EXPECT = {
    'GB': ('game boy',),
    'GBC': ('game boy color',),
    'GBA': ('game boy advance',),
    'NES': ('nes', 'nintendo entertainment system', 'famicom'),
    'SNES': ('super nintendo', 'snes', 'super famicom'),
    'MD': ('mega drive', 'megadrive', 'genesis'),
    'NGP': ('pocket',),
    'NGPC': ('pocket color',),
    'WS': ('wonderswan',),
    'WSC': ('wonderswan color',),
    'GG': ('game gear', 'gamegear'),
    'SMS': ('master system', 'mark iii'),
    'LYNX': ('lynx',),
    'POKEMINI': ('mini',),
    'PCE': ('pc engine', 'pc-engine', 'turbografx'),
    'NEOGEO': ('neo-geo', 'neo geo', 'neogeo'),
    '32X': ('32x',),
    'N64': ('nintendo 64', 'n64'),
}
EXTENSION = {'GB': '.gb', 'GBC': '.gbc', 'GBA': '.gba', 'NES': '.nes', 'SNES': '.sfc', 'MD': '.md',
             'NGP': '.ngp', 'NGPC': '.ngc', 'WS': '.ws', 'WSC': '.wsc', 'GG': '.gg', 'SMS': '.sms',
             'LYNX': '.lnx', 'POKEMINI': '.min', 'PCE': '.pce', 'NEOGEO': '.zip',
             '32X': '.32x', 'N64': '.z64'}
# Platforms whose label is kept for every region family a shell can ask for, not only the
# dump's own region: the home consoles, and the 3.0 systems, whose shells are still being drawn.
HOME = {'NES', 'SNES', 'MD', 'NGP', 'NGPC', 'WS', 'WSC', 'GG', 'SMS', 'LYNX', 'POKEMINI',
        'PCE', 'NEOGEO', '32X', 'N64'}
# What --platform accepts besides one platform.
GROUPS = {
    'all': sorted(PLATFORMS),
    '3.0': ['NGP', 'NGPC', 'WS', 'WSC', 'GG', 'SMS', 'LYNX', 'POKEMINI'],
    '3.2': ['PCE', 'NEOGEO'],
    '32x-n64': ['32X', 'N64'],
}

# HomeCartLabels.labelRegions: the regions the app ever asks for, Europe always as this block.
EUROPE = ('eu', 'fr', 'de', 'uk', 'sp', 'it', 'nl', 'se', 'au')
FAMILIES = (('us',), ('wor',), EUROPE, ('jp',), ('ss',))
SCAN, RENDER, LOGO = 'support-texture', 'support-2D', 'wheel'

# A dump's own region first, then the regions most dumps in circulation come from
# (cart-studio-web's harvest.regions_for, which slot.'s Game Boy art set was built with).
REGIONS = ('us', 'wor', 'eu', 'jp')
COUNTRY = {
    'USA': 'us', 'World': 'wor', 'Europe': 'eu', 'Japan': 'jp', 'Germany': 'de', 'France': 'fr',
    'Spain': 'sp', 'Italy': 'it', 'UK': 'uk', 'Australia': 'au', 'Netherlands': 'nl',
    'Sweden': 'se', 'Korea': 'kr', 'Brazil': 'br', 'China': 'cn',
}

# The app refuses anything outside these bounds (HomeCartLabels.labelPng).
MIN_SIDE, MAX_SIDE = 32, 4096
MAX_IMAGE = 6 * 1024 * 1024
SECRET_PARAMS = {'devid', 'devpassword', 'ssid', 'sspassword'}


# ------------------------------------------------------------ selection ---

def https(m):
    return str(m.get('url', '')).startswith('https://')


def first(medias, kind, regions):
    """The first media of a kind in the given region order, or None."""
    return next((m for region in regions for m in medias
                 if m.get('type') == kind and m.get('region') == region and https(m)), None)


def labelled(entry):
    """Whether an index entry holds a label (a scan or a front render), not only a logo."""
    return any(item[0] in (SCAN, RENDER) for item in entry or [])


def own_regions(name):
    """The region order for a dump: the country its name gives first, then REGIONS."""
    found = re.search(r'\(([^)]*)\)', name or '')
    own = COUNTRY.get(found.group(1).split(',')[0].strip()) if found else None
    first_ = [own] + (['eu'] if own in EUROPE[1:] else []) if own else []
    return tuple(dict.fromkeys(first_ + list(REGIONS)))


def home_labels(medias):
    """The label media to keep for a home cart: per region family the first scan, in the
    app's order, else the first front render. Every pick HomeCartLabels can make over
    ScreenScraper's list it makes identically over this subset (test_harvest.py)."""
    kept = []
    for family in FAMILIES:
        for kind in (SCAN, RENDER):
            hit = first(medias, kind, family)
            if hit:
                kept.append(hit)
                break
    return kept


def select(platform, name, medias):
    """What to keep for one dump: its label media (every region a home cart's shell can ask
    for; the dump's own region's scan for a Game Boy cart, as slot.'s art set has it) and one
    clear logo, for Logo Only."""
    if platform in HOME:
        kept = home_labels(medias)
    else:
        # A Europe-only game's scan is often filed under its country (fr, de, uk...), and
        # some only under another region: any scan beats none (Asterix - Sur la Trace
        # D'Idefix, Siham 2026-12-14).
        scan = (first(medias, SCAN, own_regions(name)) or first(medias, SCAN, EUROPE)
                or next((m for m in medias if m.get('type') == SCAN and https(m)), None))
        kept = [scan] if scan else []
    logo = first(medias, LOGO, own_regions(name))
    return kept + ([logo] if logo else [])


# --------------------------------------------------------- screenscraper ---

class QuotaSpent(Exception):
    pass


class Refused(Exception):
    pass


def creds():
    missing = [k for k in ('SS_DEVID', 'SS_DEVPASSWORD') if not os.environ.get(k)]
    if missing:
        sys.exit(f'set {" and ".join(missing)} in the environment')
    c = {
        'devid': os.environ['SS_DEVID'],
        'devpassword': os.environ['SS_DEVPASSWORD'],
        'softname': os.environ.get('SS_SOFTNAME') or 'slot',
        'output': 'json',
    }
    # A user account carries the quota; without one the daily allowance is small.
    if os.environ.get('SS_SSID'):
        c['ssid'] = os.environ['SS_SSID']
        c['sspassword'] = os.environ.get('SS_SSPASSWORD', '')
    return c


def call(endpoint, params, tries=4):
    """One API call, backing off rather than hammering a service that limits by design."""
    for attempt in range(tries):
        url = f'{API}/{endpoint}?' + urllib.parse.urlencode(params)
        req = urllib.request.Request(url, headers={'User-Agent': 'slot. art harvest'})
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                return json.loads(r.read().decode('utf-8', 'replace'))
        except urllib.error.HTTPError as e:
            if e.code == 404:  # not a game ScreenScraper knows: an answer, not a failure
                return None
            if e.code in (430, 431):
                raise QuotaSpent(f'ScreenScraper says the quota is spent (HTTP {e.code})')
            if e.code in (400, 401, 403, 423, 426):
                raise Refused(f'ScreenScraper refused the request (HTTP {e.code})')
            if e.code == 429 and attempt < tries - 1:
                wait = 20 * (attempt + 1)
                print(f'    rate limited, waiting {wait}s', flush=True)
                time.sleep(wait)
                continue
            raise
        except (urllib.error.URLError, json.JSONDecodeError, TimeoutError):
            if attempt == tries - 1:
                raise
            time.sleep(5 * (attempt + 1))
    return None


def quota(c):
    # ssuserInfos needs a user account; without one (as the app asks), go slowly on one thread
    # and let ScreenScraper's own 430/431 say when the day is over.
    fallback = {'per_min': 20, 'per_day': None, 'today': 0, 'threads': 1}
    if 'ssid' not in c:
        return fallback
    try:
        data = call('ssuserInfos.php', c) or {}
    except Refused as e:
        print(f'no account limits ({e}); going slowly', flush=True)
        return fallback
    u = data.get('response', {}).get('ssuser', {}) or {}

    def num(*keys):
        for k in keys:
            try:
                return int(str(u.get(k)).strip())
            except (TypeError, ValueError):
                pass
        return None
    return {
        'per_min': num('maxrequestspermin'),
        'per_day': num('maxrequestsperday'),
        'today': num('requeststoday') or 0,
        'threads': num('maxthreads') or 1,
    }


def check_systems(c, chosen):
    data = call('systemesListe.php', c)
    listed = (data or {}).get('response', {}).get('systemes', [])
    if not listed:
        sys.exit('ScreenScraper would not list its systems: check the credentials')
    names = {}
    for s in listed:
        try:
            names[int(s['id'])] = ' | '.join(str(v).lower() for v in (s.get('noms') or {}).values())
        except (TypeError, ValueError, KeyError):
            continue
    for platform in chosen:
        sid = SS_SYSTEM[platform]
        got = names.get(sid, '')
        if not any(word in got for word in SS_EXPECT[platform]):
            sys.exit(f'ScreenScraper system {sid} is "{got}", not {platform}: ids have moved')


def public(url):
    """A media url without the credentials ScreenScraper puts in it."""
    parts = urllib.parse.urlsplit(url)
    query = [(k, v) for k, v in urllib.parse.parse_qsl(parts.query) if k not in SECRET_PARAMS]
    return urllib.parse.urlunsplit(parts._replace(query=urllib.parse.urlencode(query)))


def fetch(url, tries=3):
    for attempt in range(tries):
        try:
            req = urllib.request.Request(url, headers={'User-Agent': 'slot. art harvest'})
            with urllib.request.urlopen(req, timeout=120) as r:
                body = r.read(MAX_IMAGE + 1)
            return body if 256 <= len(body) <= MAX_IMAGE else None
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            if e.code in (430, 431):
                raise QuotaSpent(f'ScreenScraper says the quota is spent (HTTP {e.code})')
            if attempt == tries - 1:
                raise
        except (urllib.error.URLError, TimeoutError):
            if attempt == tries - 1:
                raise
        time.sleep(5 * (attempt + 1))
    return None


# ----------------------------------------------------------------- files ---

def kind_of(body):
    if body.startswith(b'\x89PNG\r\n\x1a\n'):
        return '.png'
    if body.startswith(b'\xff\xd8\xff'):
        return '.jpg'
    if body[:4] == b'RIFF' and body[8:12] == b'WEBP':
        return '.webp'
    return None


def usable(body):
    """An image the app will accept: a known format, decodable, within its size bounds."""
    ext = kind_of(body) if body else None
    if not ext:
        return None
    try:
        import io
        from PIL import Image
        with Image.open(io.BytesIO(body)) as im:
            w, h = im.size
            im.verify()
        if not (MIN_SIDE <= w <= MAX_SIDE and MIN_SIDE <= h <= MAX_SIDE):
            return None
    except ImportError:
        pass  # without Pillow only the signature is checked
    except Exception:
        return None
    return ext


def as_webp(body):
    """The same pixels as lossless WebP, about a third lighter, or None to keep the original:
    without Pillow, when it would not be smaller, when the image carries a colour profile (that
    Android could honour differently) or when decoding it back gives any other pixel."""
    try:
        import io
        from PIL import Image
        with Image.open(io.BytesIO(body)) as im:
            if im.info.get('icc_profile') or im.info.get('gamma') or getattr(im, 'n_frames', 1) > 1:
                return None
            if im.mode not in ('RGB', 'RGBA', 'L', 'LA', 'P'):
                return None
            pixels = im.convert('RGBA')
        out = io.BytesIO()
        pixels.save(out, 'WEBP', lossless=True, method=6, exact=True)
        webp = out.getvalue()
        if len(webp) >= len(body):
            return None
        with Image.open(io.BytesIO(webp)) as back:
            if back.convert('RGBA').tobytes() != pixels.tobytes():
                return None
        return webp
    except Exception:
        return None


def store(body, out, webp=True):
    """Write a file under its SHA-1 and return its path relative to the set."""
    ext = usable(body)
    if not ext:
        return None
    if webp and ext == '.png':
        smaller = as_webp(body)
        if smaller:
            body, ext = smaller, '.webp'
    sha = hashlib.sha1(body).hexdigest()
    rel = f'files/{sha[:2]}/{sha}{ext}'
    dest = out / rel
    if not dest.exists():
        dest.parent.mkdir(parents=True, exist_ok=True)
        # Two games can share an image: each thread writes its own part.
        tmp = dest.with_name(f'{dest.name}.{threading.get_ident()}.part')
        tmp.write_bytes(body)
        tmp.replace(dest)
    return rel


def load(path, default):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return default


def write_json(path, data):
    """Compact and sorted, so two runs diff cleanly; atomic, so a kill leaves the old file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + '.part')
    tmp.write_text(json.dumps(data, separators=(',', ':'), sort_keys=True))
    tmp.replace(path)


# ------------------------------------------------------------------- dat ---

def parse_dat(text):
    """CRC32 -> (No-Intro name, size) for every rom of a clrmamepro dat."""
    out = {}
    for block in re.finditer(r'game\s*\((.*?)\n\)', text, re.S):
        body = block.group(1)
        name = re.search(r'^\s*name\s+"([^"]+)"', body, re.M)
        for rom in re.finditer(r'^\s*rom\s*\((.*)\)\s*$', body, re.M):
            # File names carry parentheses and words of their own: look past quoted strings.
            fields = re.sub(r'"[^"]*"', '""', rom.group(1))
            crc = re.search(r'\bcrc\s+([0-9A-Fa-f]{8})\b', fields)
            size = re.search(r'\bsize\s+(\d+)', fields)
            if name and crc:
                out.setdefault(crc.group(1).upper(), (name.group(1), int(size.group(1)) if size else 0))
    return out


def read_dat(platform, local=None, base=LIBRETRO, name=None):
    if local:
        return Path(local).read_text('utf-8', 'replace')
    if base == LIBRETRO and not name:
        base = DAT_BASE.get(platform, LIBRETRO)
    url = base + urllib.parse.quote(name or PLATFORMS[platform]) + '.dat'
    try:
        with urllib.request.urlopen(url, timeout=120) as r:
            return r.read().decode('utf-8', 'replace')
    except urllib.error.HTTPError as e:
        if e.code == 404 and base != LIBRETRO:
            return ''  # not every platform has a hacks dat
        raise


def dat_texts(platform, local=None, hacks=True):
    """The dats to read for a platform: No-Intro's (or a local one), then libretro's rom hacks
    and homebrew."""
    texts = [read_dat(platform, local)]
    if not local:
        texts += [read_dat(platform, name=extra) for extra, _, _ in EXTRA_DATS.get(platform, ())]
    if hacks and not local:
        texts.append(read_dat(platform, base=LIBRETRO_HACKS))
        texts.append(read_dat(platform, base=LIBRETRO_HOMEBREW))
    return texts


def extra_systems(platform, local=None):
    """CRC32 -> (ScreenScraper system, extension) for the dumps of a platform's EXTRA_DATS."""
    out = {}
    if not local:
        for extra, system, ext in EXTRA_DATS.get(platform, ()):
            for crc in parse_dat(read_dat(platform, name=extra)):
                out.setdefault(crc, (system, ext))
    return out


# The Neo Geo sets FinalBurn Neo plays, a copy of the list the app reads (tools/neogeo-sets
# makes it, android/app/src/main/assets/neogeo-sets.tsv in the 3.2 app): libretro's
# dat lists one dump per game, often a hack (savagereb, sdodgebh) and not every game (totc,
# columnsn), so every parent set in it is asked about too, by its own name (Siham 2026-11-28).
NEOGEO_SETS = Path(__file__).resolve().parent / 'neogeo-sets.tsv'
# Homebrew FinalBurn Neo doesn't list, asked by its set name all the same.
NEOGEO_MORE = {'neofight': 'Neo Fight'}


def fbneo_sets(text=None):
    """Set name -> (title, 0) for every parent set of the FinalBurn Neo list, and NEOGEO_MORE."""
    text = NEOGEO_SETS.read_text('utf-8') if text is None else text
    out = {}
    for line in text.splitlines():
        parts = line.split('\t')
        if len(parts) == 3 and parts[0].strip() and not parts[1].strip():
            out[parts[0].strip().lower()] = (parts[2].strip(), 0)
    for name, title in NEOGEO_MORE.items():
        out.setdefault(name, (title, 0))
    return out


def by_set(entries, stems):
    """CRC32-keyed entries and stems re-keyed by set name (the rom's file stem, lower case),
    for a platform in BY_SET. The first dump of a set name wins."""
    out = {}
    for crc, entry in entries.items():
        stem = stems.get(crc)
        if stem:
            out.setdefault(stem.lower(), entry)
    return out


def entries_for(platform, local=None, hacks=True, texts=None):
    """Every dump to ask about: No-Intro's, then libretro's known rom hacks (a No-Intro name
    wins where both list a checksum)."""
    texts = dat_texts(platform, local, hacks) if texts is None else texts
    entries = parse_dat(texts[0])
    for text in texts[1:]:
        for crc, entry in parse_dat(text).items():
            entries.setdefault(crc, entry)
    return entries


# ----------------------------------------------------------- GBA Video ---

def serial_videos(text):
    """CRC32 -> (name, 0) for the Game Boy Advance Video carts of libretro's serial dat, whose
    games carry a comment for a name and an AGB-M... serial."""
    out = {}
    for block in re.finditer(r'game\s*\((.*?)\n\)', text, re.S):
        body = block.group(1)
        name = re.search(r'^\s*(?:comment|name)\s+"([^"]+)"', body, re.M)
        serial = re.search(r'\bserial\s+"([^"]+)"', body)
        crc = re.search(r'\bcrc\s+([0-9A-Fa-f]{8})\b', re.sub(r'"[^"]*"', '""', body))
        if name and crc and (VIDEO.search(name.group(1)) or (serial and re.match(r'AGB-M', serial.group(1)))):
            out.setdefault(crc.group(1).upper(), (name.group(1), 0))
    return out


def game_names(jeu):
    names = jeu.get('noms') or []
    if isinstance(names, dict):
        names = [{'text': v} for v in names.values()]
    return [str(n.get('text', '')) for n in names if isinstance(n, dict)]


def other_titles(dat_name, names):
    """A game's ScreenScraper titles that aren't its dat name's title, each once."""
    own = dat_name.split(' (')[0].strip().lower()
    out, seen = [], {own}
    for n in names:
        n = ' '.join(n.split())
        if n and n.lower() not in seen and len(n) <= 200:
            seen.add(n.lower())
            out.append(n)
    return out


def game_roms(jeu):
    roms = jeu.get('roms') or []
    if isinstance(roms, dict):
        roms = [roms]
    if isinstance(jeu.get('rom'), dict):
        roms = roms + [jeu['rom']]
    return [r for r in roms if isinstance(r, dict)]


def video_roms(jeu):
    """CRC32 -> (name, size) for the roms of a ScreenScraper game that is a Game Boy Advance
    Video cart, named after the dump's file when it says so, else after the game."""
    names = game_names(jeu)
    out = {}
    for rom in game_roms(jeu):
        crc = str(rom.get('romcrc') or '').strip().upper()
        if not re.fullmatch(r'[0-9A-F]{8}', crc):
            continue
        file = re.sub(r'\.[A-Za-z0-9]{1,4}$', '', str(rom.get('romfilename') or '').strip())
        if VIDEO.search(file):
            name = file
        else:
            title = next((n for n in names if VIDEO.search(n)), None)
            if not title:
                continue
            name = title if title.lower().startswith('game boy advance video') else f'Game Boy Advance Video - {title}'
        try:
            size = int(str(rom.get('romsize') or 0))
        except ValueError:
            size = 0
        out.setdefault(crc, (name, size))
    return out


def discover_videos(c):
    """Every Game Boy Advance Video cart ScreenScraper's search finds: CRC32 -> (name, size)."""
    found, seen = {}, set()
    for words in VIDEO_SEARCH:
        data = call('jeuRecherche.php',
                    dict(c, systemeid=SS_SYSTEM['GBA'], recherche=words))
        games = ((data or {}).get('response') or {}).get('jeux') or []
        for jeu in games:
            if not isinstance(jeu, dict) or not jeu.get('id') or jeu['id'] in seen:
                continue
            if not any(VIDEO.search(n) for n in game_names(jeu)) and not any(
                    VIDEO.search(str(r.get('romfilename') or '')) for r in game_roms(jeu)):
                continue
            seen.add(jeu['id'])
            if not game_roms(jeu):  # the search gave the game without its dumps: ask for them
                more = call('jeuInfos.php', dict(c, gameid=jeu['id']))
                jeu = dict(jeu, **(((more or {}).get('response') or {}).get('jeu') or {}))
            got = video_roms(jeu)
            print(f"  GBA Video: {', '.join(game_names(jeu)[:1]) or jeu['id']}: {len(got)} dump(s)", flush=True)
            for crc, entry in got.items():
                found.setdefault(crc, entry)
    return found


def video_entries(c, out, today, local=None):
    """The Game Boy Advance Video carts to ask about, from libretro's serial dat and
    ScreenScraper's search, the search kept VIDEO_DAYS days."""
    path = out / '.state' / 'GBA.video.json'
    kept = load(path, {})
    found = {crc: tuple(e) for crc, e in (kept.get('entries') or {}).items()}
    stale = time.strftime('%Y-%m-%d', time.gmtime(time.time() - VIDEO_DAYS * 86400))
    if not found or kept.get('when', '') < stale:
        try:
            found = discover_videos(c) or found
            write_json(path, {'when': today, 'entries': {k: list(v) for k, v in found.items()}})
        except Exception as e:  # the search is a bonus: the serial dat still names most
            print(f'GBA Video search failed: {type(e).__name__}: {e}', flush=True)
    try:
        serial = serial_videos(Path(local).read_text('utf-8', 'replace') if local
                               else read_dat('GBA', base=LIBRETRO_SERIAL))
    except Exception as e:
        print(f'GBA Video serial dat unread: {type(e).__name__}: {e}', flush=True)
        serial = {}
    # The serial dat's No-Intro names win over ScreenScraper's, its sizes lose to them.
    for crc, (name, size) in serial.items():
        found[crc] = (name, found.get(crc, (name, 0))[1])
    return found


# --------------------------------------------------------------- parents ---

def rom_stems(text):
    """CRC32 -> the dump's file name without its extension. A rom hack's dat names there the
    game it was made from: its file keeps the original's No-Intro name."""
    out = {}
    for rom in re.finditer(r'^\s*rom\s*\((.*)\)\s*$', text, re.M):
        line = rom.group(1)
        file = re.search(r'\bname\s+"([^"]+)"', line)
        crc = re.search(r'\bcrc\s+([0-9A-Fa-f]{8})\b', re.sub(r'"[^"]*"', '""', line))
        if file and crc:
            out.setdefault(crc.group(1).upper(), re.sub(r'\.[A-Za-z0-9]{1,4}$', '', file.group(1)))
    return out


# A dump's own variations: the same cart, label and all. Anything else in its name (region,
# languages, Unl, Pirate, a publisher...) tells a different cart.
VARIANT = re.compile(r'^(Rev [\w.]+|Beta( \d+)?|Proto( \d+)?|Demo( \d+)?|Sample( \d+)?|Alt( \d+)?|'
                     r'v\d[\w.]*|Debug|Kiosk|Virtual Console|Switch Online|Aftermarket|'
                     r'\d{4}-\d{2}(-\d{2})?)$', re.I)


def game_of(name):
    """'Alpha (USA) (En,Fr) (Rev 1)' -> ('alpha', ('USA', 'En,Fr')): the cart a dump is of,
    its name's groups but its variations."""
    groups = tuple(g.strip() for g in re.findall(r'\(([^)]*)\)', name) if not VARIANT.match(g.strip()))
    title = re.sub(r'\s*(\([^)]*\)|\[[^\]]*\])', '', name).strip().lower()
    return title, groups


def derive(index, entries, stems):
    """Labels for the dumps ScreenScraper has none for, from the game they come from: a
    revision, beta, proto, demo or alternate dump wears the label of the same game in the same
    region (its plainest labelled dump), a rom hack the label of the dump its dat names.
    CRC -> the CRC whose label it wears. Only dumps asked and answered with nothing."""
    labelled = sorted((crc for crc, e in index.items() if e and crc in entries),
                      key=lambda c: (len(entries[c][0]), entries[c][0]))
    by_name = {entries[c][0]: c for c in labelled}
    by_game = {}
    for crc in labelled:
        by_game.setdefault(game_of(entries[crc][0]), crc)
    out = {}
    for crc, (name, _) in entries.items():
        if index.get(crc) != []:
            continue
        stem = stems.get(crc)
        parent = by_name.get(stem) if stem and stem != name else None
        if parent is None:
            parent = by_game.get(game_of(name))
        if parent is not None and parent != crc:
            out[crc] = parent
    return out


# ------------------------------------------------------------------ main ---

def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    ap.add_argument('--platform', choices=sorted(PLATFORMS) + list(GROUPS), default='all')
    ap.add_argument('--out', required=True, help='the art set folder, created if needed')
    ap.add_argument('--limit', type=int,
                    help='ask about at most this many games of each platform, for a trial run')
    ap.add_argument('--match', help='only dumps whose No-Intro name matches this regex')
    ap.add_argument('--dat', help='a local dat instead of libretro\'s (one platform only)')
    ap.add_argument('--no-hacks', action='store_true',
                    help='No-Intro dumps only, not libretro\'s rom hacks and homebrew')
    ap.add_argument('--no-videos', action='store_true', help='no Game Boy Advance Video discovery')
    ap.add_argument('--video-dat', help='a local serial dat for the Game Boy Advance Video carts')
    ap.add_argument('--max-minutes', type=float,
                    help='stop asking after this long, leaving a complete index (CI time limits)')
    ap.add_argument('--keep-png', action='store_true',
                    help='store ScreenScraper\'s PNGs as they are instead of as lossless WebP')
    ap.add_argument('--retry-missing', action='store_true',
                    help='ask again for dumps recorded with no label')
    ap.add_argument('--retry-after', type=float, metavar='DAYS',
                    help='ask again for dumps last answered with no label more than DAYS ago')
    ap.add_argument('--titles', action='store_true',
                    help='ask again for labelled dumps whose other titles are not known yet')
    args = ap.parse_args()

    chosen = GROUPS.get(args.platform, [args.platform])
    if args.dat and len(chosen) != 1:
        sys.exit('--dat needs a single --platform')
    out = Path(args.out)
    match = re.compile(args.match, re.I) if args.match else None

    c = creds()
    check_systems(c, chosen)
    q = quota(c)
    left = None if q['per_day'] is None else max(0, q['per_day'] - q['today'])
    print(f"quota: {q['today']} used today of {q['per_day'] or '?'}, "
          f"{q['per_min'] or '?'} a minute, {q['threads']} thread(s)", flush=True)
    if left == 0:
        sys.exit('the day\'s quota is already spent; run again tomorrow and it will resume')
    threads = max(1, min(q['threads'] or 1, 6))
    pause = threads * (60.0 / q['per_min'] if q['per_min'] else 1.2)

    deadline = time.monotonic() + args.max_minutes * 60 if args.max_minutes else None
    urls_path = out / '.state' / 'urls.json'
    urls = load(urls_path, {})  # public media url -> stored file, shared by every dump
    lock = threading.Lock()
    stop = threading.Event()
    per = {'asked': 0}  # games asked about for the platform under way, for --limit
    n = {'asked': 0, 'labelled': 0, 'none': 0, 'failed': 0, 'skipped': 0, 'downloads': 0}
    today = time.strftime('%Y-%m-%d', time.gmtime())
    cutoff = (time.strftime('%Y-%m-%d', time.gmtime(time.time() - args.retry_after * 86400))
              if args.retry_after is not None else None)

    def media_file(m):
        key = public(m['url'])
        with lock:
            # Already stored: here, or in the published set this run started from.
            if key in urls:
                return urls[key]
        body = fetch(m['url'])
        rel = store(body, out, webp=not args.keep_png) if body else None
        with lock:
            n['downloads'] += 1
            if rel:
                urls[key] = rel
        return rel

    def work(platform, index, asked, titles, crc, name, size, extra):
        with lock:
            if stop.is_set():
                return
            if args.limit and per['asked'] >= args.limit:
                return
            if (left is not None and n['asked'] >= left) or (deadline and time.monotonic() > deadline):
                stop.set()
                return
            n['asked'] += 1
            per['asked'] += 1
        system, ext = extra.get(crc, (SS_SYSTEM[platform], EXTENSION[platform]))
        if platform in BY_SET:  # an arcade set: ScreenScraper knows it by its zip's name
            params = dict(c, systemeid=system, romtype='rom', romnom=crc + ext)
            size = 0
        else:
            params = dict(c, crc=crc, systemeid=system, romtype='rom', romnom=name + ext)
        if size:
            params['romtaille'] = str(size)
        try:
            data = call('jeuInfos.php', params)
            jeu = (data or {}).get('response', {}).get('jeu') or {}
            medias = jeu.get('medias') or []
            others = other_titles(name, game_names(jeu))
            entry = []
            for m in select(platform, name, medias):
                rel = media_file(m)
                if rel:
                    entry.append([m['type'], m['region'], rel])
        except (QuotaSpent, Refused) as e:
            print(f'\nstopped: {e}', flush=True)
            stop.set()
            return
        except Exception as e:  # one bad game must not take the run down with it
            with lock:
                n['failed'] += 1
            print(f'  {name}: {type(e).__name__}: {e}', flush=True)
            return
        with lock:
            # Asked again for its titles only: a label it had stays if none comes back.
            if entry or not index.get(crc):
                index[crc] = entry
            else:
                entry = index[crc]
            titles[crc] = others
            if entry:
                asked.pop(crc, None)
            else:
                asked[crc] = today
            n['labelled' if entry else 'none'] += 1
            done = n['labelled'] + n['none']
            if done % 50 == 0:
                print(f"  ... {done} done, {n['labelled']} with a label", flush=True)
                write_json(out / f'{platform}.json', index)
                write_json(urls_path, urls)
        time.sleep(pause)

    try:
        for platform in chosen:
            # A stopped run still rewrites every platform's names (no lookups).
            texts = dat_texts(platform, args.dat, hacks=not args.no_hacks)
            entries = entries_for(platform, texts=texts)
            if platform == 'GBA' and not args.no_videos:
                videos = video_entries(c, out, today, args.video_dat)
                fresh = sum(1 for crc in videos if crc not in entries)
                for crc, entry in videos.items():
                    entries.setdefault(crc, entry)
                print(f'GBA: {len(videos)} Game Boy Advance Video dumps, {fresh} not in the dats', flush=True)
            stems = {}
            for text in texts:
                for crc, stem in rom_stems(text).items():
                    stems.setdefault(crc, stem)
            if platform in BY_SET:
                entries, stems = by_set(entries, stems), {}
                if platform == 'NEOGEO' and not args.dat:
                    sets = fbneo_sets()
                    fresh = [name for name in sets if name not in entries]
                    for name in fresh:
                        entries[name] = sets[name]
                    print(f'NEOGEO: {len(fresh)} FinalBurn Neo sets not in the dat', flush=True)
            extra = extra_systems(platform, args.dat)
            index_path = out / f'{platform}.json'
            index = load(index_path, {})
            # Labels borrowed from the game a dump comes from: ScreenScraper's own answer for
            # these was none, so they are asked again with --retry-missing and derived anew.
            derived_path = out / '.state' / f'{platform}.derived.json'
            for crc in load(derived_path, {}):
                if crc in index:
                    index[crc] = []
            # When each dump without a label was last asked about, for --retry-after.
            asked_path = out / '.state' / f'{platform}.asked.json'
            asked = load(asked_path, {})
            for crc, entry in index.items():
                if not labelled(entry):
                    asked.setdefault(crc, today)
            # The other titles of every dump asked (published for those with art).
            titles_path = out / '.state' / f'{platform}.titles.json'
            titles = load(titles_path, {})
            derived_before = load(derived_path, {})
            jobs = []
            for crc, (name, size) in sorted(entries.items(), key=lambda kv: kv[1][0]):
                if match and not match.search(name):
                    continue
                untitled = (args.titles and platform not in BY_SET and crc in index and index[crc]
                            and crc not in titles and crc not in derived_before)
                # A dump with only a logo has no label: asked again like one with nothing.
                if crc in index and not untitled and (labelled(index[crc]) or not (
                        args.retry_missing or (cutoff and asked.get(crc, today) < cutoff))):
                    n['skipped'] += 1
                    continue
                jobs.append((crc, name, size))
            print(f'{platform}: {len(entries)} dumps in the dat, {len(jobs)} to ask', flush=True)
            per['asked'] = 0
            if args.limit:
                jobs = jobs[:args.limit]
            try:
                with ThreadPoolExecutor(max_workers=threads) as pool:
                    for job in jobs:
                        if stop.is_set():
                            break
                        pool.submit(work, platform, index, asked, titles, *job, extra)
            finally:
                derived = derive(index, entries, stems)
                for crc, parent in derived.items():
                    index[crc] = index[parent]
                write_json(index_path, index)
                write_json(derived_path, derived)
                write_json(asked_path, {crc: d for crc, d in asked.items() if crc in index and not index[crc]
                                        or crc in derived})
                print(f'{platform}: {len(derived)} dumps without a label of their own wear the '
                      f'label of the game they come from', flush=True)
                # The names Cart Studio searches: every dump the set has art for.
                write_json(out / f'{platform}.names.json',
                           {crc: entries[crc][0] for crc in index if index[crc] and crc in entries})
                write_json(titles_path, titles)
                # A dump that wears its game's label also has its game's titles.
                for crc, parent in derived.items():
                    if parent in titles and crc not in titles:
                        titles[crc] = titles[parent]
                write_json(out / f'{platform}.titles.json',
                           {crc: t for crc, t in sorted(titles.items()) if t and index.get(crc)})
    except KeyboardInterrupt:
        stop.set()
        print('\nstopped by hand')
    finally:
        write_json(urls_path, urls)
        files = list((out / 'files').rglob('*.*')) if (out / 'files').exists() else []
        files = [f for f in files if not f.name.endswith('.part')]
        total = sum(f.stat().st_size for f in files)
        print(f"\n{n['labelled']} dumps labelled, {n['none']} without a label, {n['failed']} failed, "
              f"{n['skipped']} already done; {n['asked']} lookups, {n['downloads']} downloads\n"
              f"set: {len(files)} files, {total / 1048576:.1f} MiB in {out}", flush=True)


if __name__ == '__main__':
    main()
