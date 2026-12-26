//! Update check: asks GitHub for the latest MacDock release at start and every 6 hours, on a worker thread.
//! A newer version than this build puts a dot on the menu bar logo and an "Update Available" item in its menu,
//! which offers to install it: the release executable is downloaded over HTTPS, verified against its required
//! `.sha256` checksum and validated as a 64-bit Windows PE executable, atomically swapped with rollback on
//! failure, and MacDock restarts. Nothing is downloaded or installed without that click.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub const REPO: &str = "DXGatik/Mac-Dock";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const DISPLAY_VERSION: &str = "MacDock V0.13";

const MIN_EXE_BYTES: usize = 64 * 1024;
const MAX_EXE_BYTES: usize = 64 << 20;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Release {
    pub version: String,
    pub url: String,
    /// the tag exactly as GitHub has it ("v.0.8.0" / "v0.8.0"), which the asset URLs use
    pub tag: String,
    /// release executable asset name ("MacDock_V0.8.exe" or "macdock.exe")
    pub exe_asset: Option<String>,
    /// required `.sha256` asset name published alongside the executable
    pub sha_asset: Option<String>,
}

static LATEST: Mutex<Option<Release>> = Mutex::new(None);
static LAST_STATUS: Mutex<String> = Mutex::new(String::new());

pub fn status() -> String {
    lock(&LAST_STATUS).clone()
}

pub fn set_status(msg: impl Into<String>) {
    *lock(&LAST_STATUS) = msg.into();
}

pub fn has_checksum() -> bool {
    lock(&LATEST)
        .as_ref()
        .is_some_and(|r| r.exe_asset.is_some() && r.sha_asset.is_some())
}

/// An install in progress, and the outcome of the last one: Ok(version) or Err((version, page, why)).
type Outcome = Result<String, (String, String, String)>;
static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OUTCOME: Mutex<Option<Outcome>> = Mutex::new(None);

/// false while another install is running
pub fn begin_install() -> bool {
    !INSTALLING.swap(true, std::sync::atomic::Ordering::SeqCst)
}

pub fn finish_install(r: Outcome) {
    *lock(&OUTCOME) = Some(r);
}

/// The install stays "in progress" until its outcome is taken here, so a second click can't start another worker
/// in between; after a successful one it stays so for good, as MacDock is about to restart.
pub fn take_install() -> Option<Outcome> {
    let r = lock(&OUTCOME).take()?;
    if r.is_err() {
        INSTALLING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    Some(r)
}

/// "v.0.8.0" / "v0.2.10" / "V0.8" -> [0, 8, 0] / [0, 2, 10] / [0, 8]
fn parse(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V', '.', ' '])
        .split('.')
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        })
        .collect()
}

pub fn newer(a: &str, b: &str) -> bool {
    let (mut x, mut y) = (parse(a), parse(b));
    if x.is_empty() {
        return false;
    }
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

/// Rejects path traversal, separators, query/fragment injection, control chars, and overly long tags.
pub(crate) fn safe_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 64
        && !tag.contains("..")
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

/// Rejects path separators, traversal, URL metacharacters, control chars, and unexpected extensions.
pub(crate) fn safe_asset_name(name: &str, ext: &str) -> bool {
    if name.is_empty() || name.len() > 128 || name.contains("..") {
        return false;
    }
    if !name.to_ascii_lowercase().ends_with(ext) {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b' '))
        && !name.starts_with([' ', '.'])
        && !name.ends_with(' ')
}

/// Constant-time slice equality for checksum comparisons.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Parse the leading 64-hex-digit digest from a `.sha256` file (`<hex>` or `<hex>  <filename>`).
pub(crate) fn parse_sha256(sum: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(sum).ok()?;
    let tok = text.split_whitespace().next()?;
    if tok.len() == 64 && tok.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(tok.to_ascii_lowercase())
    } else {
        None
    }
}

pub(crate) fn verify_sha256(bin: &[u8], sum: &[u8]) -> bool {
    let Some(want) = parse_sha256(sum) else {
        return false;
    };
    let got = hex(&sha256(bin));
    ct_eq(got.as_bytes(), want.as_bytes())
}

/// Strict PE32+ (x86-64 Windows executable, non-DLL) validation before writing or swapping.
pub(crate) fn validate_pe_x64(bin: &[u8]) -> Result<(), &'static str> {
    if bin.len() < MIN_EXE_BYTES || bin.len() > MAX_EXE_BYTES {
        return Err("the download size is out of bounds for MacDock");
    }
    if !bin.starts_with(b"MZ") || bin.len() < 0x40 {
        return Err("the download is not a Windows executable");
    }
    let pe_off = u32::from_le_bytes([bin[0x3C], bin[0x3D], bin[0x3E], bin[0x3F]]) as usize;
    if pe_off < 0x40 || pe_off.checked_add(26).is_none_or(|end| end > bin.len()) {
        return Err("the download has a corrupted executable header");
    }
    if &bin[pe_off..pe_off + 4] != b"PE\0\0" {
        return Err("the download has an invalid PE signature");
    }
    let machine = u16::from_le_bytes([bin[pe_off + 4], bin[pe_off + 5]]);
    if machine != 0x8664 {
        return Err("the download is not an x64 executable");
    }
    let characteristics = u16::from_le_bytes([bin[pe_off + 22], bin[pe_off + 23]]);
    const IMAGE_FILE_EXECUTABLE_IMAGE: u16 = 0x0002;
    const IMAGE_FILE_DLL: u16 = 0x2000;
    if characteristics & IMAGE_FILE_EXECUTABLE_IMAGE == 0 || characteristics & IMAGE_FILE_DLL != 0 {
        return Err("the download is not a standalone executable");
    }
    let opt_magic = u16::from_le_bytes([bin[pe_off + 24], bin[pe_off + 25]]);
    if opt_magic != 0x020B {
        return Err("the download is not a PE32+ executable");
    }
    Ok(())
}

/// Only allow GitHub HTTPS URLs when opening a release page from an API response.
pub(crate) fn safe_release_url(url: &str) -> String {
    let prefix = format!("https://github.com/{REPO}/releases/");
    if url.starts_with(&prefix) && !url.chars().any(char::is_control) {
        url.to_string()
    } else {
        format!("https://github.com/{REPO}/releases/latest")
    }
}

/// One request to the GitHub API. Ok(Some) = a newer release exists.
pub fn check() -> Result<Option<(String, String)>, String> {
    let (status, body) = crate::claude_oauth::get(
        "api.github.com",
        &format!("/repos/{REPO}/releases/latest"),
        "Accept: application/vnd.github+json\r\nUser-Agent: MacDock\r\n",
    )?;
    if status == 404 {
        set_status("No published GitHub releases yet");
        *lock(&LATEST) = None;
        return Ok(None);
    }
    if status != 200 {
        let err = crate::i18n::fmt!("GitHub answered {status}", "GitHub 返回状态码 {status}");
        set_status(format!("Update check failed ({status})"));
        return Err(err);
    }
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| crate::i18n::t("bad answer").to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or_default().to_string();
    if !safe_tag(&tag) {
        set_status("Update check rejected invalid release tag");
        *lock(&LATEST) = None;
        return Err("GitHub returned an invalid release tag".into());
    }
    let clean_ver = tag
        .trim()
        .trim_start_matches(['v', 'V', '.', ' '])
        .to_string();
    let raw_url = v["html_url"].as_str().unwrap_or_default();
    let url = safe_release_url(raw_url);
    let assets = v["assets"].as_array();
    let exe_asset = assets.and_then(|arr| {
        arr.iter()
            .filter_map(|a| a["name"].as_str())
            .filter(|n| safe_asset_name(n, ".exe"))
            .find(|n| n.to_ascii_lowercase().contains("macdock"))
            .or_else(|| {
                arr.iter()
                    .filter_map(|a| a["name"].as_str())
                    .find(|n| safe_asset_name(n, ".exe"))
            })
            .map(str::to_string)
    });
    let sha_asset = assets.and_then(|arr| {
        let want = exe_asset
            .as_deref()
            .map(|e| format!("{}.sha256", e.to_ascii_lowercase()));
        arr.iter()
            .filter_map(|a| a["name"].as_str())
            .filter(|n| safe_asset_name(n, ".sha256"))
            .find(|n| want.as_deref() == Some(n.to_ascii_lowercase().as_str()))
            .map(str::to_string)
    });
    let found = newer(&tag, CURRENT).then(|| (clean_ver.clone(), url.clone()));
    if found.is_some() {
        if sha_asset.is_some() && exe_asset.is_some() {
            set_status(format!("Update available: v{clean_ver}"));
        } else {
            set_status(format!("Update v{clean_ver} (missing .sha256 checksum)"));
        }
    } else {
        set_status(format!("Up to date ({DISPLAY_VERSION})"));
    }
    *lock(&LATEST) = found.clone().map(|(version, url)| Release {
        version,
        url,
        tag,
        exe_asset,
        sha_asset,
    });
    Ok(found)
}

/// The newer release found by the last check, if any: (version, page url).
pub fn available() -> Option<(String, String)> {
    lock(&LATEST)
        .as_ref()
        .map(|r| (r.version.clone(), r.url.clone()))
}

const UA: &str = "User-Agent: MacDock\r\n";

/// "macdock.exe" -> "macdock.exe.update-new" / "macdock.exe.update-old", next to it. Names only the updater uses,
/// so clean-up never touches a backup someone made by hand.
fn beside(exe: &Path, ext: &str) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(ext);
    p.into()
}

/// Write `bin` to `.update-new`, sync & verify bytes on disk, move `exe` aside to `.update-old`,
/// and rename `.update-new` into `exe`. Rolls back `.update-old -> exe` on any swap error.
pub(crate) fn swap_with_rollback(exe: &Path, bin: &[u8]) -> Result<(), String> {
    let (new, old) = (beside(exe, ".update-new"), beside(exe, ".update-old"));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&new)?;
        f.write_all(bin)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&new);
        return Err(crate::i18n::fmt!(
            "could not write next to macdock.exe ({e})",
            "无法写入 macdock.exe 所在目录（{e}）"
        ));
    }
    // Re-read the staged file before touching the running binary to guard against truncated/corrupt writes.
    let staged_ok = std::fs::read(&new)
        .map(|disk| disk.len() == bin.len() && ct_eq(&sha256(&disk), &sha256(bin)))
        .unwrap_or(false);
    if !staged_ok {
        let _ = std::fs::remove_file(&new);
        return Err("staged update failed disk integrity verification".into());
    }
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(crate::i18n::fmt!(
            "could not move the running macdock.exe aside ({e})",
            "无法备份当前的 macdock.exe（{e}）"
        ));
    }
    if let Err(e) = std::fs::rename(&new, exe) {
        let back = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&new);
        return Err(match back {
            Ok(()) => crate::i18n::fmt!(
                "could not put the new macdock.exe in place ({e})",
                "无法替换 macdock.exe（{e}）"
            ),
            Err(b) => crate::i18n::fmt!(
                "could not put the new macdock.exe in place ({e}), nor the old one back ({b}): rename {} to macdock.exe",
                "替换 macdock.exe 失败（{e}），恢复旧版也失败（{b}）。请将 {} 重命名为 macdock.exe",
                old.display()
            ),
        });
    }
    Ok(())
}

/// Download the checked newer release executable, require and verify its `.sha256`, validate its PE32+ x64 header,
/// and atomically swap it into place with rollback on failure.
pub fn install(version: &str) -> Result<(), String> {
    if !newer(version, CURRENT) {
        return Err("refusing to install a stale or equal version".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (tag, exe_asset, sha_asset) = {
        let g = lock(&LATEST);
        let Some(r) = g.as_ref().filter(|r| r.version == version) else {
            return Err("no checked release metadata matches this version".into());
        };
        if !newer(&r.tag, CURRENT) || !safe_tag(&r.tag) {
            return Err("checked release tag is invalid or stale".into());
        }
        let Some(exe_name) = r.exe_asset.clone().filter(|n| safe_asset_name(n, ".exe")) else {
            return Err("release does not contain a valid executable asset".into());
        };
        let Some(sha_name) = r
            .sha_asset
            .clone()
            .filter(|n| safe_asset_name(n, ".sha256"))
        else {
            return Err("refusing unsigned update: missing matching .sha256 checksum file".into());
        };
        (r.tag.clone(), exe_name, sha_name)
    };
    let enc = |s: &str| s.replace(' ', "%20");
    let base = format!("/{REPO}/releases/download/{}", enc(&tag));
    // Fetch checksum first (small) so we fail fast if it is unavailable or malformed.
    let (st, sum) = crate::claude_oauth::get_bytes(
        "github.com",
        &format!("{base}/{}", enc(&sha_asset)),
        UA,
        4096,
    )?;
    if st != 200 {
        return Err(crate::i18n::fmt!(
            "GitHub answered {st} for {sha_asset}",
            "下载 {sha_asset} 时 GitHub 返回状态码 {st}"
        ));
    }
    if parse_sha256(&sum).is_none() {
        return Err("the release checksum file is invalid".into());
    }
    let (st, bin) = crate::claude_oauth::get_bytes(
        "github.com",
        &format!("{base}/{}", enc(&exe_asset)),
        UA,
        MAX_EXE_BYTES,
    )?;
    if st != 200 {
        return Err(crate::i18n::fmt!(
            "GitHub answered {st} for {exe_asset}",
            "下载 {exe_asset} 时 GitHub 返回状态码 {st}"
        ));
    }
    if !verify_sha256(&bin, &sum) {
        return Err(crate::i18n::t("the download does not match its checksum").into());
    }
    validate_pe_x64(&bin).map_err(str::to_string)?;
    swap_with_rollback(&exe, &bin)
}

/// Remove the macdock.exe.update-old an update left behind. The old process may still be on its way out, so a few tries.
pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old = beside(&exe, ".update-old");
    if !old.exists() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..40 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Streaming SHA-256 (FIPS 180-4) — processes 64-byte blocks directly without cloning the whole file buffer.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let compress = |h: &mut [u32; 8], chunk: &[u8; 64]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = *h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    };
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut iter = data.chunks_exact(64);
    for chunk in iter.by_ref() {
        let block: &[u8; 64] = chunk.try_into().unwrap_or(&[0u8; 64]);
        compress(&mut h, block);
    }
    let rem = iter.remainder();
    let mut tail = [0u8; 64];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    if rem.len() >= 56 {
        compress(&mut h, &tail);
        tail = [0u8; 64];
    }
    tail[56..64].copy_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    compress(&mut h, &tail);
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

pub fn start() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20)); // let start-up and the network settle
        loop {
            let _ = check();
            std::thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_pe_x64(len: usize, machine: u16, characteristics: u16, opt_magic: u16) -> Vec<u8> {
        let mut b = vec![0u8; len];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        b[0x96..0x98].copy_from_slice(&characteristics.to_le_bytes());
        b[0x98..0x9A].copy_from_slice(&opt_magic.to_le_bytes());
        b
    }

    #[test]
    fn sha256_known_answers() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            hex(&sha256(long)),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            hex(&sha256(&vec![b'a'; 1_000_000])),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn verifies_checksums_and_rejects_bad_sums() {
        let data = b"macdock-binary-payload";
        let sum = format!(
            "{}  MacDock_V0.8.exe\n",
            hex(&sha256(data)).to_ascii_uppercase()
        );
        assert!(verify_sha256(data, sum.as_bytes()));
        assert!(!verify_sha256(b"tampered", sum.as_bytes()));
        assert!(!verify_sha256(data, b""));
        assert!(!verify_sha256(data, b"not-a-checksum"));
        assert!(!verify_sha256(data, &[b'z'; 64]));
    }

    #[test]
    fn validates_pe_x64_and_rejects_invalid_binaries() {
        let ok = fake_pe_x64(MIN_EXE_BYTES, 0x8664, 0x0022, 0x020B);
        assert!(validate_pe_x64(&ok).is_ok());
        assert!(validate_pe_x64(&ok[..1024]).is_err());
        assert!(validate_pe_x64(&fake_pe_x64(MIN_EXE_BYTES, 0x014C, 0x0022, 0x010B)).is_err()); // x86
        assert!(validate_pe_x64(&fake_pe_x64(MIN_EXE_BYTES, 0x8664, 0x2022, 0x020B)).is_err()); // DLL
        assert!(validate_pe_x64(&fake_pe_x64(MIN_EXE_BYTES, 0x8664, 0x0022, 0x010B)).is_err()); // non-PE32+
        let mut bad_mz = ok.clone();
        bad_mz[0] = b'X';
        assert!(validate_pe_x64(&bad_mz).is_err());
        let mut bad_lfanew = ok.clone();
        bad_lfanew[0x3C..0x40].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        assert!(validate_pe_x64(&bad_lfanew).is_err());
    }

    #[test]
    fn rejects_unsafe_tags_assets_and_urls() {
        assert!(safe_tag("v0.8.0"));
        assert!(safe_tag("v.0.7.1"));
        assert!(!safe_tag("../evil"));
        assert!(!safe_tag("v0.8/../../main"));
        assert!(!safe_tag("v0.8?x=1"));
        assert!(safe_asset_name("MacDock_V0.8.exe", ".exe"));
        assert!(safe_asset_name("MacDock_V0.8.exe.sha256", ".sha256"));
        assert!(!safe_asset_name("../MacDock.exe", ".exe"));
        assert!(!safe_asset_name("sub/MacDock.exe", ".exe"));
        assert!(!safe_asset_name("MacDock.exe?raw=1", ".exe"));
        assert!(!safe_asset_name("MacDock.txt", ".exe"));
        assert_eq!(
            safe_release_url("https://evil.example/MacDock"),
            format!("https://github.com/{REPO}/releases/latest")
        );
        assert_eq!(
            safe_release_url(&format!("https://github.com/{REPO}/releases/tag/v0.8.0")),
            format!("https://github.com/{REPO}/releases/tag/v0.8.0")
        );
    }

    #[test]
    fn refuses_stale_or_unverified_install() {
        assert!(install("0.1.0").is_err());
        assert!(install(CURRENT).is_err());
        *lock(&LATEST) = Some(Release {
            version: "99.0.0".into(),
            url: format!("https://github.com/{REPO}/releases/tag/v99.0.0"),
            tag: "v99.0.0".into(),
            exe_asset: Some("MacDock_V99.0.exe".into()),
            sha_asset: None,
        });
        assert!(!has_checksum());
        let err = install("99.0.0").unwrap_err();
        assert!(err.contains("checksum"));
        *lock(&LATEST) = None;
    }

    #[test]
    fn swap_with_rollback_replaces_and_preserves_old_on_missing_exe() {
        let dir = std::env::temp_dir().join(format!("macdock_upd_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("macdock.exe");
        std::fs::write(&exe, b"old-binary").unwrap();
        swap_with_rollback(&exe, b"new-binary").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new-binary");
        assert_eq!(
            std::fs::read(beside(&exe, ".update-old")).unwrap(),
            b"old-binary"
        );
        assert!(!beside(&exe, ".update-new").exists());
        // Calling when `exe` does not exist must fail cleanly and leave no stray `.update-new`.
        let missing = dir.join("does-not-exist.exe");
        assert!(swap_with_rollback(&missing, b"payload").is_err());
        assert!(!beside(&missing, ".update-new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compares_versions() {
        assert!(newer("v0.2.0", "0.1.2"));
        assert!(newer("v.0.7.1", "0.7.0"));
        assert!(!newer("v.0.7.0", "0.7.0"));
        assert!(newer("V0.8", "0.7.0"));
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("v0.1.2", "0.1.2"));
        assert!(!newer("0.1.1", "0.1.2"));
        assert!(!newer("", "0.1.2"));
    }

    /// Downloads the latest release and checks it, without swapping anything: cargo test -- --ignored live_download
    #[test]
    #[ignore]
    fn live_download() {
        assert!(
            !super::REPO.is_empty(),
            "configure REPO in src/update.rs first"
        );
        let (_, body) = crate::claude_oauth::get(
            "api.github.com",
            &format!("/repos/{}/releases/latest", super::REPO),
            "Accept: application/vnd.github+json\r\nUser-Agent: MacDock\r\n",
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let tag = v["tag_name"].as_str().unwrap().to_string();
        assert!(safe_tag(&tag));
        let base = format!("/{}/releases/download/{tag}", super::REPO);
        let (st, bin) = crate::claude_oauth::get_bytes(
            "github.com",
            &format!("{base}/macdock.exe"),
            super::UA,
            MAX_EXE_BYTES,
        )
        .unwrap();
        let (_, sum) = crate::claude_oauth::get_bytes(
            "github.com",
            &format!("{base}/macdock.exe.sha256"),
            super::UA,
            4096,
        )
        .unwrap();
        println!("{tag}: {st}, {} bytes", bin.len());
        assert_eq!(st, 200);
        assert!(verify_sha256(&bin, &sum));
        assert!(validate_pe_x64(&bin).is_ok());
    }

    /// Hits the real GitHub API: cargo test -- --ignored live_check
    #[test]
    #[ignore]
    fn live_check() {
        let r = super::check();
        println!("{:?}", r);
        assert!(r.is_ok());
    }
}
