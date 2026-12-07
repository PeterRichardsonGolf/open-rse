#!/usr/bin/env python3
"""The push guard: refuses what must not leave this machine.

Always checked (every remote, the private one included):
  - game assets: by extension, by folder, by magic bytes;
  - personal data: any word or phrase in the private denylist, emails other than the noreply
    addresses, home folder paths, IP addresses, user@host forms, session temp paths, keys, tokens,
    .env files, MAC addresses;
Checked for public pushes only:
  - reverse-engineering material in comments and docs (addresses in the game's program, decompiler
    names, confidence tags, pointers to private notes). The menus extractor is the one exception.

The denylist is NOT in the repository: ~/.config/rogue-reborn/guard-denylist.txt (override with
RR_GUARD_DENYLIST; create it with tools/guard-init.sh). One entry a line, `#` comments, matched
case-insensitively as a whole word or phrase (IPs exactly). A line `meta-ok:ENTRY` is allowed in
a commit's author and committer name and email only. A missing denylist fails closed.
False positives go in tools/guard-allow.txt as `path:pattern  # reason`.

  check_public.sh                      the files git tracks here, as a public push (RE check on)
  check_public.sh --private ...        the same, RE check off (any mode)
  check_public.sh --tree REF           the whole tree of a commit
  check_public.sh --range A..B         every commit in a range: contents, names, messages, authors
  check_public.sh --staged             the staged changes (pre-commit hook; RE check off)
  check_public.sh --message FILE       a commit message (commit-msg hook)
  check_public.sh --prepush NAME URL   what a push would send (pre-push hook; reads git's stdin)
  check_public.sh --text [FILE]        a text (stdin if no FILE): issue comments, PR bodies, notes
  check_public.sh --binary FILE        the strings of a built binary (release builds)
  check_public.sh --self-test          run against built-in fixtures and a made-up denylist

Also checked: commit identities (author, committer, annotated-tag tagger) against the meta-ok
entries; signed commits and tags (refused unless RR_GUARD_ALLOW_SIGNED=1); ref names; picture
metadata (EXIF, XMP, text chunks, comments: GPS and camera make or model fail); UTF-16 and UTF-32
text; long base64 runs; compiled files; names that never belong (CLAUDE.md, .claude/, *.jsonl,
keys...). A public push may carry only refs/heads/public-export, or a ref allowlisted as
`ref:refs/heads/NAME  # reason`, no commit of the private history, no submodules, no LFS.

Output never repeats matched private text: it names the file, line and rule, or "denylist entry #N".
"""
import os
import re
import subprocess
import sys

PRIVATE_REMOTE = "rogue-reborn-blackops"
ASSET_EXT = set(
    "rsb crp map sob qob rob dmp skl dam anim kit act mis pln mdf lst rsv wav ogg bmp tga dds pcx "
    "fdf brf stp ass exe dll tbl".split()
)
ASSET_DIRS = ("data/", "music/", "addons/", "debug/", "sessions/")
# Pictures are allowed by name (the README screenshots), if their bytes are that picture
PICTURE_MAGIC = {
    "png": (b"\x89PNG\r\n\x1a\n",),
    "jpg": (b"\xff\xd8\xff",),
    "jpeg": (b"\xff\xd8\xff",),
    "gif": (b"GIF8",),
    "webp": (b"RIFF",),
}
MAGIC = [
    (b"\x89PNG\r\n\x1a\n", "PNG image"),
    (b"\xff\xd8\xff", "JPEG image"),
    (b"GIF8", "GIF image"),
    (b"RIFF", "RIFF container (WAV, WebP, AVI)"),
    (b"OggS", "Ogg audio"),
    (b"ID3", "MP3 audio"),
    (b"fLaC", "FLAC audio"),
    (b"DDS ", "DDS image"),
    (b"PK\x03\x04", "zip archive"),
    (b"7z\xbc\xaf\x27\x1c", "7z archive"),
    (b"\x1f\x8b", "gzip archive"),
    (b"Rar!", "rar archive"),
    (b"MZ", "Windows executable"),
    (b"\x7fELF", "ELF executable"),
]
COMPILED_EXT = set("pyc pyo o so a rlib dylib lib obj class jar".split())
FORBIDDEN_NAMES = {"claude.md", "handoff.md", "config.cfg", "live.json", "known_hosts"}
FORBIDDEN_DIRS = (".claude", "reference", "sessions", "debug", "__pycache__")
FORBIDDEN_EXT = {"jsonl", "pem", "key"}
BASE64_RE = re.compile(r"[A-Za-z0-9+/]{200,}={0,2}")
# Allowed to talk about the executable: the extractor reads the user's own copy
EXEMPT_RE = ("tools/menus_extract.py", "tools/menus/", "tools/test_menus_extract.py", "tools/check_public.py", "tools/check_public.sh")

# Reverse-engineering material. Wherever it appears: no legitimate use anywhere
ANYWHERE = [
    r"FUN_[0-9a-fA-F]{8}", r"DAT_[0-9a-fA-F]{8}", r"R6BO\.exe", r"RogueSpear\.exe", r"\bGhidra\b",
    r"rea" r"-box", r"\bre/[a-z-]+\.md", r"\bre/refs/", r"decompil",
]
# Only in comments (real hex constants live in code)
COMMENT = [
    r"\b0x(?:00)?[4-8][0-9a-fA-F]{5}\b", r"\w\+0x[0-9a-fA-F]+\b", r"(?<![\w\]])\[(?:C|L|G|N)\]", r"\bthe exe\b", r"\bexe's\b", r"\bexe 0x",
    r"\bnot traced\b", r"\btraced from\b", r"\(traced:", r"\bINFERRED\b", r"\bunread\b",
    r"(?<!\w)\+0x[0-9a-fA-F]{2,4}\b", r"\bstudy of the (?:original|exe)\b", r"\bBlack Ops build\b",
]
ANYWHERE_RE = re.compile("|".join(ANYWHERE))
COMMENT_RE = re.compile("|".join(COMMENT), re.I)

# Personal data and the dev environment: generic rules, no personal data needed. The few literal
# prefixes are split so that this file does not trip its own rules.
EMAIL_RE = re.compile(r"[A-Za-z0-9._%+-]+@([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})")
SIMPLE_RULES = [
    ("home folder path", re.compile(r"/ho" "me/[A-Za-z0-9_][A-Za-z0-9._-]*|/Us" r"ers/[A-Za-z0-9_][A-Za-z0-9._-]*|[Cc]:\\+Us" r"ers\\+[\w.-]+")),
    ("user@host form", re.compile(r"\b(?:ssh|scp|rsync|sftp)\b[^\n]*?\s[\w.-]+@[\w.-]+|\b[\w.-]+@[\w.-]+:[~/\w.]")),
    ("session temp path", re.compile(r"/tm" r"p/claude-")),
    ("private key", re.compile(r"-----BEGIN [A-Z ]*PRIVATE" r" KEY-----")),
    ("token", re.compile(r"\bgh" r"p_[A-Za-z0-9]{20,}|github_" r"pat_[A-Za-z0-9_]{20,}|\bsk" r"-[A-Za-z0-9]{20,}|\bAK" r"IA[0-9A-Z]{16}\b|\bxox[bp]-[A-Za-z0-9-]{10,}")),
    ("MAC address", re.compile(r"\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b")),
]

def _ipv4_ok(m):
    return all(int(o) <= 255 for o in m.group(0).split("/")[0].split("."))


def _gps_ok(m):
    lat, lon = float(m.group(1)), float(m.group(2))
    return abs(lat) <= 90 and abs(lon) <= 180


_H = r"[0-9A-Fa-f]{1,4}"
_NAME_STOP = ("key keys agent into to access config from is or and the a an for with tunnel server client connection session host in on when if "
              "as at by it not uses using remote user command support your you we they this that can will may then also name names address login needs starts makes flag option")
# (kind, regex, validator): every network, host, phone and address shape
NET_RULES = [
    ("IP address", re.compile(r"(?<![\d.])(?:\d{1,3}\.){3}\d{1,3}(?:/\d{1,2})?(?![\d]|\.\d)"), _ipv4_ok),
    ("IPv6 address", re.compile(r"(?<![\w:.])(?:(?:" + _H + r":){7}" + _H + r"|(?:" + _H + r":){1,6}:(?:" + _H + r"(?::" + _H + r"){0,4})?(?![\w:])|::1(?![\w:]))"), None),
    ("host and port", re.compile(r"\b(?:localhost|[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.(?!(?:cfg|rs|toml|md|txt|py|sh|json|lock|c|h|S|inc|hex|png|webp|svg|rsb|map)\b)[A-Za-z]{2,}):\d{2,5}\b"), None),
    ("private or local host name", re.compile(r"\b[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.(?:local|lan|home|internal|intranet|corp|ts\.net|home\.arpa)(?![\w.(\[]|\)[.\[])|https?://localhost\b"), None),
    ("ssh or network config line", re.compile(r"(?m)^\s*(?:Host|HostName|IdentityFile|ProxyJump|ProxyCommand|Endpoint|AllowedIPs|PrivateKey|PresharedKey)\s*[= ]\s*[^\s:#]"), None),
    ("Wi-Fi network setting", re.compile(r"(?i)\b(?:wpa-)?ssid\s*[=:]\s*\S|\bpsk\s*=\s*\S"), None),
    ("host name in a command", re.compile(r"\b(?:ssh|scp|sftp)\s+(?:-\S+\s+)*(?!(?:" + "|".join(_NAME_STOP.split()) + r")\b)[A-Za-z0-9][\w.-]*(?=\s|:|$)|\b(?:scp|rsync)\b[^\n]*\s[A-Za-z][\w.-]*:[~/\w.]"), None),
    ("host name set to a value", re.compile(r"\b[A-Z][A-Z0-9_]*HOST=(?![$\"'`]?[$\"'`<(\s]|$)[^\s$\"']+|--host\s+(?![-$<\"'\[A-Z_]+\b)[A-Za-z0-9][\w.-]*"), None),
    ("phone number", re.compile(r"(?<![\w.+-])\+\d{1,3}[ .-]\(?\d{1,4}\)?[ .-]\d{2,4}[ .-]\d{2,4}\b|(?<![\d.\-])\(?\d{3}\)?[-. ]\d{3}[-.]\d{4}(?![\d.\-])"), None),
    ("street address", re.compile(r"\b\d{1,6}\s+(?:[NSEW]\.?\s+)?(?:[A-Z][a-z]+\s+){1,3}(?:St|Street|Ave|Avenue|Rd|Road|Blvd|Boulevard|Dr|Drive|Ln|Lane|Ct|Court|Way|Pl|Place|Hwy|Highway)\b|\b(?:Suite|Ste|Apt|Unit)\s*#\s*\d+|\bP\.?\s?O\.?\s+Box\s+\d+"), None),
    ("postal code", re.compile(r"\b[A-Z]{2}\s+\d{5}(?:-\d{4})?\b|\b[ABCEGHJ-NPRSTVXY]\d[ABCEGHJ-NPRSTV-Z]\s\d[ABCEGHJ-NPRSTV-Z]\d\b"), None),
    ("GPS coordinates", re.compile(r"(?<![\d.])(-?[1-9]\d?\.\d{4,})\s*,\s*(-?\d{1,3}\.\d{4,})(?![\d.])"), _gps_ok),
]
NET_KINDS = {k for k, _, _ in NET_RULES} | {"user@host form"}
EMAIL_OK_DOMAIN = "users.noreply.github.com"
EMAIL_OK_FULL = ("noreply@" "anthropic.com",)

HERE = os.path.dirname(os.path.abspath(__file__))
ALLOW_FILE = os.path.join(HERE, "guard-allow.txt")


def ext_of(path):
    base = os.path.basename(path)
    return base.rsplit(".", 1)[1] if "." in base else ""


# ---- The private denylist ---------------------------------------------------------------

class Denylist:
    """Entries numbered from 1 in file order. `meta_ok` entries are allowed in author fields."""

    def __init__(self, lines):
        self.entries = []
        for raw in lines:
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            meta_ok = line.lower().startswith("meta-ok:")
            text = line[8:].strip() if meta_ok else line
            if not text:
                continue
            if re.fullmatch(r"\d{1,3}(?:\.\d{1,3}){3}", text):
                rx = re.compile(r"(?<![\d.])" + re.escape(text) + r"(?!\.?\d)")
            else:
                rx = re.compile(r"(?<!\w)" + re.escape(text) + r"(?!\w)", re.I)
            self.entries.append((len(self.entries) + 1, meta_ok, rx))

    def hits(self, text, meta=False):
        return [n for n, ok, rx in self.entries if not (meta and ok) and rx.search(text)]


def default_denylist_path():
    return os.environ.get("RR_GUARD_DENYLIST") or os.path.expanduser("~/.config/rogue-reborn/guard-denylist.txt")


def load_denylist(path=None):
    path = path or default_denylist_path()
    try:
        with open(path, encoding="utf-8") as f:
            return Denylist(f.read().split("\n"))
    except OSError:
        return None


def load_allow(path=ALLOW_FILE):
    """[(path, pattern)] from `path:pattern  # reason` lines; a line without a reason is ignored."""
    out = []
    try:
        with open(path, encoding="utf-8") as f:
            for raw in f:
                line = raw.rstrip("\n")
                if not line.strip() or line.lstrip().startswith("#"):
                    continue
                if " #" not in line:
                    print(f"guard-allow: ignored (no reason): {line.split(':', 1)[0]}", file=sys.stderr)
                    continue
                spec = line.split(" #", 1)[0].strip()
                if ":" in spec:
                    p, pat = spec.split(":", 1)
                    out.append((p.strip(), pat.strip()))
    except OSError:
        pass
    return out


# ---- Scanning one file ------------------------------------------------------------------

def comment_text(path, text):
    """(line, text) of the comments in `text`, or of every line for a prose file."""
    base = os.path.basename(path)
    ext = ext_of(path)
    lines = text.split("\n")
    if ext in {"md", "txt", "rst"} or base == "TODO":
        return list(enumerate(lines, 1))
    out = []
    if ext in {"rs", "c", "h", "S", "inc"}:
        in_block = False
        for i, line in enumerate(lines, 1):
            rest, got = line, ""
            while rest:
                if in_block:
                    end = rest.find("*/")
                    if end < 0:
                        got += rest
                        rest = ""
                    else:
                        got += rest[:end]
                        rest = rest[end + 2:]
                        in_block = False
                else:
                    a, b = rest.find("//"), rest.find("/*")
                    if a >= 0 and (b < 0 or a < b):
                        got += rest[a + 2:]
                        rest = ""
                    elif b >= 0:
                        in_block = True
                        rest = rest[b + 2:]
                    else:
                        rest = ""
            if got:
                out.append((i, got))
    elif ext in {"py", "sh", "toml", "mk", "gitignore", "gitattributes", "rules", "hex"} or base in ("Makefile", "config.toml") or ext == "":
        for i, line in enumerate(lines, 1):
            j = line.find("#")
            if j >= 0:
                out.append((i, line[j + 1:]))
    if ext == "py":
        for m in re.finditer(r'("""|\'\'\')(.*?)\1', text, re.S):
            start = text.count("\n", 0, m.start(2)) + 1
            for k, line in enumerate(m.group(2).split("\n")):
                out.append((start + k, line))
    return out


def is_text(data):
    try:
        data.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return b"\0" not in data


def generic_kinds(text):
    """The kinds of personal-data or dev-environment text found in one string."""
    kinds = []
    for m in EMAIL_RE.finditer(text):
        whole = m.group(0).lower()
        if m.group(1).lower() != EMAIL_OK_DOMAIN and whole not in EMAIL_OK_FULL:
            kinds.append("email address")
            break
    for kind, rx, ok in NET_RULES:
        for m in rx.finditer(text):
            if ok is None or ok(m):
                kinds.append(kind)
                break
    for kind, rx in SIMPLE_RULES:
        if rx.search(text):
            kinds.append(kind)
    return kinds


def text_findings(text, deny, meta=False):
    """[(line, what)] for personal data in `text`; `what` never repeats the text."""
    found = []
    if deny is not None:
        for n, ok, rx in deny.entries:
            if meta and ok:
                continue
            if rx.search(text):
                for i, line in enumerate(text.split("\n"), 1):
                    if rx.search(line):
                        found.append((i, f"denylist entry #{n}"))
    if generic_kinds(text):
        for i, line in enumerate(text.split("\n"), 1):
            for k in generic_kinds(line):
                found.append((i, k))
    return found


def public_excluded():
    """Paths listed in tools/public-exclude.txt."""
    try:
        with open(os.path.join(HERE, "public-exclude.txt"), encoding="utf-8") as f:
            return [l.strip() for l in f if l.strip() and not l.lstrip().startswith("#")]
    except OSError:
        return ["src/viewarms.rs", "src/viewhand.rs", "src/render/arms.rs", "src/render/view_model.rs", "tools/arms/"]


def decode_wide(data):
    """UTF-16 or UTF-32 text (a BOM, or NULs between ASCII letters) as UTF-8 bytes; else as is."""
    for bom, enc in ((b"\xff\xfe\x00\x00", "utf-32"), (b"\x00\x00\xfe\xff", "utf-32"), (b"\xff\xfe", "utf-16"), (b"\xfe\xff", "utf-16")):
        if data.startswith(bom):
            try:
                return data.decode(enc).encode("utf-8")
            except UnicodeError:
                return data
    head = data[:400]
    if len(head) >= 8 and b"\0" in head:
        for enc, step in (("utf-16-le", 2), ("utf-16-be", 2), ("utf-32-le", 4), ("utf-32-be", 4)):
            try:
                s = data.decode(enc)
            except UnicodeError:
                continue
            if s and sum(c.isprintable() or c in "\r\n\t" for c in s[:400]) > 0.95 * len(s[:400]):
                return s.encode("utf-8")
    return data


def exif_findings(tiff):
    """(texts, flags) from an EXIF block: strings to scan; GPS and camera make or model flagged."""
    import struct
    texts, flags = [], []
    if tiff[:2] == b"II":
        e = "<"
    elif tiff[:2] == b"MM":
        e = ">"
    else:
        return texts, ["unreadable EXIF"]
    sizes = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 7: 1, 9: 4, 10: 8}
    seen = set()

    def u16(o):
        return struct.unpack_from(e + "H", tiff, o)[0]

    def u32(o):
        return struct.unpack_from(e + "I", tiff, o)[0]

    def ifd(off, kind):
        if off in seen or off + 2 > len(tiff):
            return
        seen.add(off)
        n = u16(off)
        if kind == "gps" and n > 0:
            flags.append("GPS tags")
        for i in range(n):
            o = off + 2 + 12 * i
            tag, typ, cnt = u16(o), u16(o + 2), u32(o + 4)
            total = sizes.get(typ, 1) * cnt
            at = o + 8 if total <= 4 else u32(o + 8)
            if tag in (0x8769, 0x8825):
                ifd(u32(o + 8), "exif" if tag == 0x8769 else "gps")
            elif typ in (2, 7) and total:
                s = tiff[at:at + total].rstrip(b"\0").decode("latin1")
                if tag in (0x010F, 0x0110):
                    flags.append("camera make or model")
                texts.append(s)
            elif kind != "gps" and tag in (0x010F, 0x0110):
                flags.append("camera make or model")

    try:
        ifd(u32(4), "ifd0")
    except (struct.error, IndexError, ValueError):
        flags.append("unreadable EXIF")
    return texts, flags


def picture_metadata(data):
    """(texts, flags): the text in a picture's metadata, and what must fail by itself."""
    import struct
    import zlib
    texts, flags = [], []

    def add_exif(block):
        tx, fl = exif_findings(block[6:] if block.startswith(b"Exif\0\0") else block)
        texts.extend(tx)
        flags.extend(fl)

    try:
        if data.startswith(b"\x89PNG"):
            pos = 8
            while pos + 8 <= len(data):
                ln, typ = struct.unpack_from(">I4s", data, pos)
                body = data[pos + 8:pos + 8 + ln]
                if typ == b"tEXt":
                    texts.append(body.decode("latin1"))
                elif typ == b"zTXt":
                    kw, rest = body.split(b"\0", 1)
                    texts.append(kw.decode("latin1") + " " + zlib.decompress(rest[1:]).decode("utf-8", "replace"))
                elif typ == b"iTXt":
                    kw, rest = body.split(b"\0", 1)
                    comp = rest[0]
                    rest = rest[2:].split(b"\0", 2)[2]
                    texts.append(kw.decode("latin1") + " " + (zlib.decompress(rest) if comp else rest).decode("utf-8", "replace"))
                elif typ == b"eXIf":
                    add_exif(body)
                pos += 12 + ln
        elif data.startswith(b"RIFF") and data[8:12] == b"WEBP":
            pos = 12
            while pos + 8 <= len(data):
                typ, ln = struct.unpack_from("<4sI", data, pos)
                body = data[pos + 8:pos + 8 + ln]
                if typ == b"EXIF":
                    add_exif(body)
                elif typ == b"XMP ":
                    texts.append(body.decode("utf-8", "replace"))
                pos += 8 + ln + (ln & 1)
        elif data.startswith(b"\xff\xd8"):
            pos = 2
            while pos + 4 <= len(data) and data[pos] == 0xFF:
                m = data[pos + 1]
                if m == 0xDA:
                    break
                ln = struct.unpack_from(">H", data, pos + 2)[0]
                body = data[pos + 4:pos + 2 + ln]
                if m == 0xE1 and body.startswith(b"Exif\0\0"):
                    add_exif(body)
                elif m == 0xE1:
                    texts.append(body.decode("utf-8", "replace"))
                elif m in (0xFE, 0xED):
                    texts.append(body.decode("latin1"))
                pos += 2 + ln
        elif data.startswith(b"GIF8"):
            pos = 13
            if data[10] & 0x80:
                pos += 3 * (2 << (data[10] & 7))

            def blocks(p):
                out = b""
                while p < len(data) and data[p]:
                    out += data[p + 1:p + 1 + data[p]]
                    p += 1 + data[p]
                return out, p + 1

            while pos < len(data):
                b = data[pos]
                if b == 0x3B:
                    break
                if b == 0x21:
                    label = data[pos + 1]
                    if label == 0xFF:
                        pos += 3 + data[pos + 2]
                    else:
                        pos += 2
                    body, pos = blocks(pos)
                    if label in (0xFE, 0xFF):
                        texts.append(body.decode("latin1"))
                elif b == 0x2C:
                    flag = data[pos + 9]
                    pos += 10
                    if flag & 0x80:
                        pos += 3 * (2 << (flag & 7))
                    pos += 1
                    _, pos = blocks(pos)
                else:
                    break
    except (struct.error, IndexError, ValueError, zlib.error):
        flags.append("unreadable metadata")
    return texts, flags


def svg_findings(text):
    out = []
    if re.search(r"inkscape:export-(?:file|x|y)?name|sodipodi:(?:docname|absref)", text):
        out.append("a document or export file name")
    if re.search(r"<(?:dc:(?:creator|publisher|contributor)|cc:Agent)\b", text):
        out.append("a creator")
    m = re.search(r"<metadata\b[^>]*>(.*?)</metadata>", text, re.S)
    if m and re.search(r"<dc:(?:title|source)\b[^>]*>\s*[^<\s]", m.group(1)):
        out.append("metadata text")
    return out


def scan_file(path, data, deny, re_check, allow=()):
    """Offenders in one file (name and contents) as 'path[:line]: reason' strings."""
    bad = []
    low = path.lower()
    ext = ext_of(low)
    base = os.path.basename(low)
    if ext in ASSET_EXT:
        return [f"{path}: game asset by extension (.{ext})"]
    if any(low.startswith(d) for d in ASSET_DIRS):
        return [f"{path}: under a game data folder"]
    if base == ".env" or base.startswith(".env."):
        bad.append(f"{path}: environment file")
    parts = path.split("/")
    if (base in FORBIDDEN_NAMES or ext in FORBIDDEN_EXT or re.match(r"(plan|review)-.*\.md$", base)
            or base.startswith("id_") or any(p.lower() in FORBIDDEN_DIRS for p in parts[:-1])):
        return bad + [f"{path}: a file that never belongs in the repository"]
    if ext in COMPILED_EXT:
        return bad + [f"{path}: compiled file"]
    if re_check and any(path == e or (e.endswith("/") and path.startswith(e)) for e in public_excluded()):
        return bad + [f"{path}: not for a public push (tools/public-exclude.txt)"]
    if re_check and base == ".gitmodules":
        return bad + [f"{path}: submodules are not allowed in a public push"]
    if deny is not None:
        for n in deny.hits(path):
            bad.append(f"{path}: denylist entry #{n} in the file name")
    for k in generic_kinds(path):
        bad.append(f"{path}: {k} in the file name")
    if ext in PICTURE_MAGIC:
        if not any(data.startswith(m) for m in PICTURE_MAGIC[ext]):
            bad.append(f"{path}: not the picture its name says")
        else:
            texts, flags = picture_metadata(data)
            bad += [f"{path}: picture metadata: {fl}" for fl in flags]
            for tx in texts:
                bad += [f"{path}: picture metadata: {w}" for _, w in text_findings(tx, deny)]
        return bad
    data = decode_wide(data)
    if not is_text(data):
        kind = next((n for m, n in MAGIC if data.startswith(m)), "binary file")
        return bad + [f"{path}: {kind}"]
    text = data.decode("utf-8")
    lines = text.split("\n")

    def allowed(n):
        return any(p == path and pat in lines[n - 1] for p, pat in allow if 0 < n <= len(lines))

    for n, what in text_findings(text, deny):
        if path in ("tools/check_public.py", "tools/guard-allow.txt") and what in NET_KINDS:
            continue
        if what.startswith("denylist") or not allowed(n):
            bad.append(f"{path}:{n}: {what}")
    for m in BASE64_RE.finditer(text):
        if re.search(r"[G-Zg-z+/]", m.group(0)):
            n = text.count("\n", 0, m.start()) + 1
            if not allowed(n):
                bad.append(f"{path}:{n}: long base64 run")
    if ext == "svg":
        for what in svg_findings(text):
            bad.append(f"{path}: svg metadata: {what}")
    if re_check and base == ".gitattributes" and re.search(r"filter\s*=\s*lfs", text):
        bad.append(f"{path}: LFS is not allowed in a public push")
    if re_check and not any(path == e or (e.endswith("/") and path.startswith(e)) for e in EXEMPT_RE):
        for n, line in enumerate(lines, 1):
            m = ANYWHERE_RE.search(line)
            if m and not allowed(n):
                bad.append(f"{path}:{n}: reverse-engineering material ({m.group(0)})")
        for n, line in comment_text(path, text):
            m = COMMENT_RE.search(line)
            if m and not allowed(n):
                bad.append(f"{path}:{n}: reverse-engineering material ({m.group(0)})")
    return bad


def scan_meta(label, name, email, deny):
    bad = []
    if deny is not None and any(ok for _, ok, _ in deny.entries):
        # Only the pseudonym's identity may sign: the email must be a meta-ok entry
        if not any(ok and rx.search(email) for _, ok, rx in deny.entries):
            bad.append(f"{label}: identity is not an allowed (meta-ok) one")
    if deny is not None:
        for field, v in (("name", name), ("email", email)):
            for n in deny.hits(v, meta=True):
                bad.append(f"{label}: denylist entry #{n} in the {field}")
    for k in generic_kinds(name):
        bad.append(f"{label}: {k} in the name")
    for k in generic_kinds(email):
        bad.append(f"{label}: {k} in the email")
    return bad


def scan_message(label, text, deny, re_check):
    bad = []
    for n, what in text_findings(text, deny):
        bad.append(f"{label}: message line {n}: {what}")
    if re_check:
        m = ANYWHERE_RE.search(text) or COMMENT_RE.search(text)
        if m:
            bad.append(f"{label}: message: reverse-engineering material ({m.group(0)})")
    return bad


def check(files, deny=None, re_check=True, allow=()):
    """files: {path: bytes}. Returns a sorted list of offenders."""
    bad = []
    for path, data in files.items():
        bad += scan_file(path, data, deny, re_check, allow)
    return sorted(set(bad))


# ---- Reading git ------------------------------------------------------------------------

def git(*args, stdin=None):
    return subprocess.run(("git",) + args, check=True, capture_output=True, input=stdin).stdout


def git_ok(*args):
    return subprocess.run(("git",) + args, capture_output=True).returncode == 0


class Blobs:
    """Blob contents by sha, one `git cat-file --batch` process."""

    def __init__(self):
        self.p = subprocess.Popen(["git", "cat-file", "--batch"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def get(self, sha):
        self.p.stdin.write(sha.encode() + b"\n")
        self.p.stdin.flush()
        head = self.p.stdout.readline().split()
        if len(head) < 3:
            return b""
        data = self.p.stdout.read(int(head[2]))
        self.p.stdout.read(1)
        return data

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def tree_entries(rev):
    """[(path, sha)] of a commit's whole tree."""
    out = []
    for rec in git("ls-tree", "-r", "-z", rev).decode("utf-8", "replace").split("\0"):
        if rec:
            meta, path = rec.split("\t", 1)
            parts = meta.split()
            if parts[1] == "blob":
                out.append((path, parts[2]))
    return out


def commit_changes(commit):
    """[(path, sha)] of the files a commit adds or changes."""
    out = []
    raw = git("diff-tree", "-r", "-z", "--root", "--no-renames", "--no-commit-id", "--diff-filter=ACMRT", commit).decode("utf-8", "replace")
    parts = raw.split("\0")
    for i in range(0, len(parts) - 1, 2):
        meta = parts[i].split()
        if len(meta) >= 5 and meta[1] != "160000":
            out.append((parts[i + 1], meta[3]))
    return out


class Scanner:
    def __init__(self, deny, re_check, allow):
        self.deny, self.re_check, self.allow = deny, re_check, allow
        self.blobs = Blobs()
        self.memo = {}
        self.bad = []

    def file(self, where, path, sha):
        key = (path, sha)
        if key not in self.memo:
            self.memo[key] = scan_file(path, self.blobs.get(sha), self.deny, self.re_check, self.allow)
        self.bad += [f"{where}{o}" for o in self.memo[key]]

    def tree(self, rev, where=""):
        for path, sha in tree_entries(rev):
            self.file(where, path, sha)

    def commit(self, c):
        short = c[:9]
        raw = git("show", "-s", "--format=%an%x00%ae%x00%cn%x00%ce%x00%B", c).decode("utf-8", "replace")
        an, ae, cn, ce, msg = (raw.split("\0", 4) + [""] * 5)[:5]
        self.bad += scan_meta(f"{short} author", an, ae, self.deny)
        self.bad += scan_meta(f"{short} committer", cn, ce, self.deny)
        self.bad += scan_message(f"{short}", msg, self.deny, self.re_check)
        if not os.environ.get("RR_GUARD_ALLOW_SIGNED") and re.search(rb"^gpgsig", git("cat-file", "commit", c), re.M):
            self.bad.append(f"{short}: signed commit (a signing key can carry an identity)")
        for path, sha in commit_changes(c):
            self.file(f"{short} ", path, sha)

    def tag(self, ref, sha):
        """An annotated tag object: its tagger and signature. Returns the commit it points at."""
        raw = git("cat-file", "tag", sha).decode("utf-8", "replace")
        head, _, body = raw.partition("\n\n")
        m = re.search(r"^tagger (.*) <(.*)> \d+ [+-]\d+$", head, re.M)
        label = f"tag {ref}"
        if m:
            self.bad += scan_meta(label, m.group(1), m.group(2), self.deny)
        else:
            self.bad.append(f"{label}: no tagger")
        self.bad += scan_message(label, body, self.deny, self.re_check)
        if not os.environ.get("RR_GUARD_ALLOW_SIGNED") and re.search(r"BEGIN (?:PGP|SSH|SIGNED)", body):
            self.bad.append(f"{label}: signed tag")
        return git("rev-parse", sha + "^{commit}").decode().strip()

    def ref_name(self, name):
        if self.deny is not None:
            self.bad += [f"ref {name}: denylist entry #{n}" for n in self.deny.hits(name)]
        self.bad += [f"ref {name}: {k}" for k in generic_kinds(name)]

    def close(self):
        self.blobs.close()


def report(bad, what):
    bad = sorted(set(bad))
    for line in bad:
        print(line)
    if bad:
        print(f"check_public: {len(bad)} offender(s): not publishable")
        return 1
    print(f"check_public: ok ({what})")
    return 0


# ---- Modes ------------------------------------------------------------------------------

def mode_checkout(deny, re_check, allow):
    files = {}
    for name in git("ls-files", "-z").decode().split("\0"):
        if name and os.path.isfile(name):
            with open(name, "rb") as f:
                files[name] = f.read()
    return report(check(files, deny, re_check, allow), f"{len(files)} files")


def mode_tree(rev, deny, re_check, allow):
    s = Scanner(deny, re_check, allow)
    s.tree(rev)
    n = len(tree_entries(rev))
    s.close()
    return report(s.bad, f"{n} files")


def mode_range(spec, deny, re_check, allow):
    commits = git("rev-list", "--reverse", "--no-merges", spec).decode().split()
    s = Scanner(deny, re_check, allow)
    for c in commits:
        s.commit(c)
    s.close()
    return report(s.bad, f"{len(commits)} commits")


def mode_staged(deny, allow):
    names = git("diff", "--cached", "--name-only", "-z", "--diff-filter=ACMR").decode().split("\0")
    files = {n: git("show", f":{n}") for n in names if n}
    bad = check(files, deny, False, allow)
    ident = git("var", "GIT_AUTHOR_IDENT").decode().strip()
    m = re.match(r"(.*) <(.*)> \d+ [+-]\d+", ident)
    if m:
        bad += scan_meta("author identity", m.group(1), m.group(2), deny)
    return report(bad, f"{len(files)} staged files")


def mode_message(path, deny):
    with open(path, encoding="utf-8", errors="replace") as f:
        text = f.read()
    return report(scan_message("message", text, deny, False), "message")


def private_lineage():
    """Commits of the private history: reachable from our own branches, not from upstream's."""
    heads = [r for r in ("blackops", "blackops-local") if git_ok("rev-parse", "--verify", "-q", r)]
    if not heads:
        return set()
    return set(git("rev-list", *heads, "--not", "--remotes=upstream", "--remotes=origin").decode().split())


def mode_prepush(remote, url, deny, allow):
    private = PRIVATE_REMOTE in (url or "")
    re_check = not private
    zero = re.compile(r"0+")
    s = Scanner(deny, re_check, allow)
    allowed_refs = {pat for p, pat in allow if p == "ref"}
    lineage = None
    refs = 0
    for line in sys.stdin.read().split("\n"):
        parts = line.split()
        if len(parts) < 4 or zero.fullmatch(parts[1]):
            continue
        local_ref, local, remote_ref, remote_sha = parts[:4]
        refs += 1
        s.ref_name(remote_ref)
        s.ref_name(local_ref)
        if not private and local_ref != "refs/heads/public-export" and local_ref not in allowed_refs:
            s.bad.append(f"ref {local_ref}: only public-export may be pushed to a public remote")
        if git("cat-file", "-t", local).decode().strip() == "tag":
            local = s.tag(local_ref, local)
        if not zero.fullmatch(remote_sha) and git_ok("cat-file", "-e", remote_sha + "^{commit}"):
            # Commits already public on upstream are not ours to check (its own authors)
            spec = [f"{remote_sha}..{local}", "--not", "--remotes=upstream"]
        else:
            spec = [local, "--not", f"--remotes={remote}", "--remotes=upstream"]
            s.tree(local, "tip ")
        commits = git("rev-list", "--reverse", "--no-merges", *spec).decode().split()
        if not private:
            if lineage is None:
                lineage = private_lineage()
            s.bad += [f"{c[:9]}: a commit of the private history in a public push" for c in commits if c in lineage]
        for c in commits:
            s.commit(c)
    s.close()
    return report(s.bad, f"{refs} refs, {'private' if private else 'public'} remote")


def mode_text(path, deny, re_check, allow):
    data = sys.stdin.buffer.read() if path is None else open(path, "rb").read()
    label = path or "stdin"
    bad = scan_file(label, decode_wide(data), deny, re_check, allow) if is_text(decode_wide(data)) else [f"{label}: not text"]
    bad = [b for b in bad if "game data folder" not in b]
    return report(bad, "text")


def mode_binary(path, deny):
    try:
        out = subprocess.run(["strings", "-a", path], capture_output=True, check=True).stdout.decode("utf-8", "replace")
    except (OSError, subprocess.CalledProcessError):
        with open(path, "rb") as f:
            raw = f.read()
        out = "\n".join(m.group(0).decode("latin1") for m in re.finditer(rb"[\x20-\x7e]{6,}", raw))
    bad = []
    seen = set()
    for n, what in text_findings(out, deny):
        if (n, what) not in seen:
            seen.add((n, what))
            bad.append(f"{path}: strings line {n}: {what}")
    return report(bad, "binary")


# ---- Self-test --------------------------------------------------------------------------

def self_test():
    at, dot = "@", "."
    deny = Denylist([
        "# made-up names for the test", "Alice Example", "alice-box", "10.99.88" ".77", "meta-ok:Bob Builder",
        "meta-ok:bob" + at + "users.noreply.github.com",
    ])
    home, tmp = "/ho" + "me/", "/tm" + "p/claude-"
    ok = {
        "src/a.rs": b"const SEED: u32 = 0x00412345; // plain words\nlet x = 0x5b3a90; /* fine */\n",
        "README.md": b"Bring your own copy of the game. Version 3.4.20, built 2026-12-07 in std::time::Duration.\n",
        "screenshots/a.png": b"\x89PNG\r\n\x1a\nrest",
        "screenshots/b.webp": b"RIFF\0\0\0\0WEBP",
        "tools/menus_extract.py": b"# 0x005b3a90 FUN_005ff820 R6BO.exe\n",
        "scripts/x.sh": b"#!/bin/sh\necho 0x00412345\n",
        "src/f.rs": b"fn f() { let h = 0x0045a3b1u32; } // a hash seed in code is fine\n",
        "src/g.rs": ("// by 12345+x" + at + "users.noreply.github.com and noreply" + at + "anthropic.com\nmatch x { n " + at + " 1..=2 => {} }\n").encode(),
        "docs/h.md": b"Alicia Examples and alice-boxes are other words.\n",
    }
    got = check(ok, deny)
    assert got == [], got
    cases = {
        "data/a.txt": b"x",
        "x/Level.RSB": b"x",
        "music/a.txt": b"x",
        "data/menus.toml": b"x",
        "x/sound.WAV": b"x",
        "x/noext": b"OggS\0\0",
        "x/pic.dat": b"\x89PNG\r\n\x1a\n",
        "x/arc.dat": b"PK\x03\x04\0\0",
        "x/fake.png": b"MZ\x90\0\0",
        "src/a.rs": b"fn f() {\n    // the original (0x0055e760) does it\n}\n",
        "src/b.rs": b"/* line one\n   FUN_005ff820 here */\n",
        "src/c.rs": b"// traced from the engine\n",
        "src/d.rs": b"// confidence [L]\n",
        "src/e.rs": b"let s = \"Ghidra\";\n",
        "docs/x.md": b"see re/menus.md\n",
        "docs/y.md": b"address 0x005b3a90\n",
        "tools/z.py": b"# a note\nx = 1  # DAT_00812345\n",
        "tools/w.py": b'"""the docstring\nR6BO.exe\n"""\n',
        "t.toml": b"# decompiled this\n",
        "src/g.rs": b"// RogueSpear.exe reads it\n",
        # personal data and the dev environment
        "n/a.md": b"met ALICE example today\n",
        "n/b.md": b"ssh alice-box now\n",
        "n/c.md": b"at 10.99.88" b".77 port 1\n",
        "n/d.md": b"build on 10.20.30" b".40\n",
        "n/e.md": ("mail carol" + at + "example" + dot + "com\n").encode(),
        "n/f.md": ("cd " + home + "carol/work\n").encode(),
        "n/g.md": ("ssh carol" + at + "buildhost uptime\n").encode(),
        "n/h.md": ("scp f carol" + at + "buildhost:~/x\n").encode(),
        "n/i.md": (tmp + "abc/scratch\n").encode(),
        "n/j.md": ("-----BEGIN RSA PRIVATE" + " KEY-----\n").encode(),
        "n/k.md": ("token gh" + "p_" + "a" * 30 + "\n").encode(),
        "n/l.md": ("key AK" + "IA" + "A" * 16 + "\n").encode(),
        "n/m.md": b"nic aa:bb:cc:dd" b":ee:ff\n",
        ".env": b"X=1\n",
        "sub/.env.local": b"X=1\n",
        "Bob Builder/notes.md": b"x\n",
        "n/o.md": b"Bob Builder wrote this\n",
    }
    def J(*p):
        return "".join(p).encode()

    # Network, host, phone and address shapes: documentation addresses and 555-01xx numbers,
    # split so that this file does not trip its own rules
    shapes = {
        "ip": J("at 192.0", ".2.7 now"),
        "ip loopback": J("on 127.0", ".0.1 only"),
        "cidr": J("net 198.51", ".100.0/24"),
        "ipv6": J("addr 2001:db8", "::1 up"),
        "ipv6 loopback": J("bind ::", "1 now"),
        "host port": J("go to example", ".net:27960 now"),
        "localhost port": J("open local", "host:8080 now"),
        "url with ip": J("see http://203.0", ".113.9/x"),
        "private name": J("the box", ".lan is up"),
        "tailscale": J("peer box.tail1234", ".ts.net up"),
        "ssh config": J("Host build", "box\n  HostName x\n"),
        "identity file": J("  Identity", "File ~/k\n"),
        "wireguard": J("Endpoint = x", "\nAllowedIPs = y\n"),
        "wifi": J("ssid", "=HomeNet\n"),
        "ssh host": J("run ss", "h buildbox uptime"),
        "ssh with option": J("run ss", "h -p 22 buildbox uptime"),
        "host env": J("RR_BUILD_", "HOST=buildbox cargo"),
        "host flag": J("rr --ho", "st buildbox now"),
        "phone na": J("call 202-", "555-0143 now"),
        "phone parens": J("call (202) ", "555-0143 now"),
        "phone dots": J("call 202.", "555.0143 now"),
        "phone intl": J("call +1 202 ", "555 0143 now"),
        "phone uk": J("call +44 20 ", "7946 0958 now"),
        "street": J("at 12 Oak ", "Street today"),
        "street dir": J("at 400 N Main ", "Ave today"),
        "po box": J("write P", "O Box 12"),
        "suite": J("room Sui", "te #4"),
        "zip": J("in Springfield, I", "L 62704"),
        "canada": J("in K1A", " 0B1 now"),
        "gps": J("at 37.7749", ", -122.4194 now"),
    }
    for name, data in shapes.items():
        assert check({"s/" + name.replace(" ", "_") + ".md": data}, deny), f"should fail: {name}"
    fine = {
        "ok1": b"version 3.4.20 and 1.2.3 and 0x3a90\n",
        "ok2": b"a list [1.5, 2.25, 100.0] and 10.5, 20.25 and frames 120-240\n",
        "ok3": b"Host: the host is a word; ssh is a protocol; ssh key pairs\n",
        "ok4": b"RR_BUILD_HOST=$host and --host NAME and --host --level\n",
        "ok5": b"on 2026-12-07 at 12:30:45 in std::collections::HashMap<K, V>\n",
        "ok6": b"there are 5 Large Rooms and 3 Doors\n",
        "ok7": b"coordinates 27461.9, 31759.4 and 0.7754, 0.3\n",
    }
    for name, data in fine.items():
        assert check({"f/" + name + ".md": data}, deny) == [], (name, check({"f/" + name + ".md": data}, deny))
    for path, data in cases.items():
        assert check({path: data}, deny), f"should fail: {path}"
    # Meta: allowed in the author fields only
    assert scan_meta("c", "Bob Builder", "bob" + at + "users.noreply.github.com", deny) == []
    assert scan_meta("c", "Alice Example", "x" + at + "users.noreply.github.com", deny)
    assert scan_meta("c", "Dan", "dan" + at + "example" + dot + "org", deny)
    assert scan_message("m", "Bob Builder said hi", deny, False)
    assert scan_message("m", "fine\n\nCo-Authored-By: Claude <noreply" + at + "anthropic.com>", deny, True) == []
    assert scan_message("m", "see re/menus.md", deny, True) and not scan_message("m", "see re/menus.md", deny, False)
    assert scan_meta("c", "Bob Builder", "bob" + at + "elsewhere" + dot + "org", deny)
    # Hidden and compiled things, and names that never belong
    import struct
    import zlib
    wide = "contact alice-box now\n".encode("utf-16")
    assert check({"n/p.md": wide}, deny)
    assert check({"n/q.md": ("x" * 150 + "Zz+" * 30 + "\n").encode()}, deny)
    assert check({"n/hex.hex": ("ab" * 200 + "\n").encode()}, deny) == []
    for bad_name in ("CLAUDE.md", "docs/HANDOFF.md", "PLAN-qa.md", "x/.claude/settings.json", "reference/a.txt", "a/b.jsonl", "k.pem",
                     "id_ed25519", "x/known_hosts", "config.cfg", "live.json", "m.pyc", "__pycache__/a.txt", "lib.so", "x.rlib", ".gitmodules"):
        assert check({bad_name: b"x\n"}, deny), bad_name
    assert check({"src/viewarms.rs": b"x\n"}, deny) and not check({"src/viewarms.rs": b"x\n"}, deny, re_check=False)
    assert check({".gitattributes": b"*.bin filter=lfs diff=lfs\n"}, deny)
    assert check({".gitattributes": b"*.bin filter=lfs\n"}, deny, re_check=False) == []
    # Picture metadata: text chunks and EXIF are read, GPS and camera make fail
    def chunk(typ, body):
        return struct.pack(">I", len(body)) + typ + body + b"\0\0\0\0"
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", b"\0" * 13)
    assert check({"p.png": png + chunk(b"tEXt", b"Comment\0made by Alice Example") + chunk(b"IEND", b"")}, deny)
    assert check({"p.png": png + chunk(b"zTXt", b"Comment\0\0" + zlib.compress(b"at 10.99.88" b".77")) + chunk(b"IEND", b"")}, deny)
    assert check({"p.png": png + chunk(b"IEND", b"")}, deny) == []
    def tiff(entries, gps=False):
        out = b"II*\0" + struct.pack("<I", 8) + struct.pack("<H", len(entries))
        data = b""
        base = 8 + 2 + 12 * len(entries) + 4
        for tag, text in entries:
            s = text + b"\0"
            out += struct.pack("<HHII", tag, 2, len(s), base + len(data))
            data += s
        return out + b"\0\0\0\0" + data
    cam = tiff([(0x010F, b"SomeMaker")])
    assert check({"p.png": png + chunk(b"eXIf", cam) + chunk(b"IEND", b"")}, deny)
    webp = b"RIFF" + struct.pack("<I", 0) + b"WEBP" + b"EXIF" + struct.pack("<I", len(cam)) + cam
    assert check({"w.webp": webp}, deny)
    assert check({"j.jpg": b"\xff\xd8\xff\xfe" + struct.pack(">H", 2 + 21) + b"hello alice-box today" + b"\xff\xda\0\0"}, deny)
    gif = b"GIF89a" + struct.pack("<HHBBB", 1, 1, 0, 0, 0) + b"\x21\xfe" + bytes([14]) + b"Alice Example!" [:14] + b"\0;"
    assert check({"g.gif": gif}, deny)
    svg_bad = b'<svg xmlns:inkscape="x" inkscape:export-filename="out.png"></svg>'
    assert check({"a.svg": svg_bad}, deny)
    assert check({"a.svg": b'<svg viewBox="0 0 1 1"><path d="M0 0"/></svg>'}, deny) == []
    # Identity: refs and public-only rules
    s = Scanner.__new__(Scanner)
    s.deny, s.bad = deny, []
    s.ref_name("refs/heads/alice-box-fix")
    assert s.bad
    # Text mode and the RE check can be off; the personal checks cannot
    # The RE check can be off; the personal checks cannot
    assert check({"src/a.rs": b"// FUN_005ff820\n"}, deny, re_check=False) == []
    assert check({"n/c.md": b"at 10.99.88" b".77\n"}, deny, re_check=False)
    # The allowlist lets a false positive through by path and pattern, never a denylist entry
    assert scan_file("t", b"build on alice-box\n", deny, True)
    allow = [("n/d.md", "10.20.30" ".40")]
    assert check({"n/d.md": b"build on 10.20.30" b".40\n"}, deny, allow=allow) == []
    assert check({"n/c.md": b"at 10.99.88" b".77\n"}, deny, allow=[("n/c.md", "10.99.88" ".77")])
    assert check({"other.md": b"build on 10.20.30" b".40\n"}, deny, allow=allow)
    # A missing denylist is not the same as an empty one
    assert load_denylist("/nonexistent/guard-denylist.txt") is None
    print("check_public self-test: ok")


def main(argv):
    args = argv[1:]
    if args == ["--self-test"]:
        self_test()
        return 0
    private = "--private" in args
    args = [a for a in args if a != "--private"]
    deny = load_denylist()
    if deny is None:
        print(f"check_public: no denylist at {default_denylist_path()}: refusing (fail closed).")
        print("Create it with tools/guard-init.sh, or point RR_GUARD_DENYLIST at one.")
        return 3
    allow = load_allow()
    re_check = not private
    if not args:
        return mode_checkout(deny, re_check, allow)
    if args[0] == "--tree" and len(args) == 2:
        return mode_tree(args[1], deny, re_check, allow)
    if args[0] == "--range" and len(args) == 2:
        return mode_range(args[1], deny, re_check, allow)
    if args[0] == "--staged":
        return mode_staged(deny, allow)
    if args[0] == "--message" and len(args) == 2:
        return mode_message(args[1], deny)
    if args[0] == "--text" and len(args) <= 2:
        return mode_text(args[1] if len(args) == 2 else None, deny, True, allow)
    if args[0] == "--binary" and len(args) == 2:
        return mode_binary(args[1], deny)
    if args[0] == "--prepush" and len(args) == 3:
        return mode_prepush(args[1], args[2], deny, allow)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
