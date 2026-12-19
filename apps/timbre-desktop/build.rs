//! Embed the multi-size Windows icon (`RT_GROUP_ICON` #1, loaded by GPUI's
//! `LoadImageW` and Windows Explorer/Taskbar) plus `VS_VERSION_INFO` metadata
//! into `timbre-desktop.exe` using pure Rust `std` with zero external crates.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

fn main() -> Result<(), String> {
    emit_cargo("cargo:rerun-if-changed=assets/timbre.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        emit_cargo("cargo:warning=skipping Windows resource embedding on non-MSVC target");
        return Ok(());
    }

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let out_dir = env::var("OUT_DIR").map_err(|e| e.to_string())?;
    let ico_path = Path::new(&manifest_dir).join("assets").join("timbre.ico");
    let ico_bytes =
        fs::read(&ico_path).map_err(|e| format!("failed to read {}: {e}", ico_path.display()))?;
    let version = env::var("CARGO_PKG_VERSION").map_err(|e| e.to_string())?;

    let res_bytes = build_res(&ico_bytes, &version)?;
    let res_path: PathBuf = Path::new(&out_dir).join("timbre.res");
    fs::write(&res_path, res_bytes)
        .map_err(|e| format!("failed to write {}: {e}", res_path.display()))?;

    emit_cargo(&format!("cargo:rustc-link-arg-bins={}", res_path.display()));
    Ok(())
}

fn emit_cargo(line: &str) {
    println!("{line}");
}

struct IcoFrame<'a> {
    width: u8,
    height: u8,
    colors: u8,
    planes: u16,
    bit_count: u16,
    data: &'a [u8],
}

fn parse_ico(bytes: &[u8]) -> Result<Vec<IcoFrame<'_>>, String> {
    let header = bytes
        .get(0..6)
        .ok_or_else(|| "ico header too short".to_owned())?;
    let reserved = read_u16(header, 0)?;
    let kind = read_u16(header, 2)?;
    let count = usize::from(read_u16(header, 4)?);
    if reserved != 0 || kind != 1 || count == 0 {
        return Err("invalid ICO header".to_owned());
    }
    let mut frames = Vec::with_capacity(count);
    for idx in 0..count {
        let off = 6_usize
            .checked_add(
                idx.checked_mul(16)
                    .ok_or_else(|| "ico overflow".to_owned())?,
            )
            .ok_or_else(|| "ico overflow".to_owned())?;
        let entry = bytes
            .get(off..off + 16)
            .ok_or_else(|| "ico directory truncated".to_owned())?;
        let size = usize::try_from(read_u32(entry, 8)?).map_err(|e| e.to_string())?;
        let data_off = usize::try_from(read_u32(entry, 12)?).map_err(|e| e.to_string())?;
        let end = data_off
            .checked_add(size)
            .ok_or_else(|| "ico payload overflow".to_owned())?;
        let data = bytes
            .get(data_off..end)
            .ok_or_else(|| "ico payload out of range".to_owned())?;
        frames.push(IcoFrame {
            width: *entry
                .first()
                .ok_or_else(|| "ico entry missing width".to_owned())?,
            height: *entry
                .get(1)
                .ok_or_else(|| "ico entry missing height".to_owned())?,
            colors: *entry
                .get(2)
                .ok_or_else(|| "ico entry missing colors".to_owned())?,
            planes: read_u16(entry, 4)?,
            bit_count: read_u16(entry, 6)?,
            data,
        });
    }
    Ok(frames)
}

pub(crate) fn build_res(ico_bytes: &[u8], version: &str) -> Result<Vec<u8>, String> {
    let frames = parse_ico(ico_bytes)?;
    let mut out = Vec::with_capacity(ico_bytes.len() + 2048);

    // Mandatory 32-byte Win32 .res empty header record.
    append_res_record(&mut out, 0, 0, &[])?;

    // Emit RT_ICON resources #1..=#N and corresponding GRPICONDIR payload.
    let count_u16 = u16::try_from(frames.len()).map_err(|_| "too many icon frames".to_owned())?;
    let mut grp = Vec::with_capacity(6 + frames.len() * 14);
    grp.extend_from_slice(&0_u16.to_le_bytes());
    grp.extend_from_slice(&1_u16.to_le_bytes());
    grp.extend_from_slice(&count_u16.to_le_bytes());

    for (idx, frame) in frames.iter().enumerate() {
        let icon_id = u16::try_from(idx + 1).map_err(|_| "icon id overflow".to_owned())?;
        append_res_record(&mut out, RT_ICON, icon_id, frame.data)?;
        let len_u32 = u32::try_from(frame.data.len()).map_err(|_| "icon too large".to_owned())?;
        let planes = if frame.planes == 0 { 1 } else { frame.planes };
        let bit_count = if frame.bit_count == 0 {
            32
        } else {
            frame.bit_count
        };
        grp.push(frame.width);
        grp.push(frame.height);
        grp.push(frame.colors);
        grp.push(0);
        grp.extend_from_slice(&planes.to_le_bytes());
        grp.extend_from_slice(&bit_count.to_le_bytes());
        grp.extend_from_slice(&len_u32.to_le_bytes());
        grp.extend_from_slice(&icon_id.to_le_bytes());
    }

    // Group icon #1 matches GPUI's `LoadImageW(module, PCWSTR(1), IMAGE_ICON, ...)`.
    append_res_record(&mut out, RT_GROUP_ICON, 1, &grp)?;

    // VS_VERSION_INFO resource #1 for Windows Explorer & Task Manager details.
    let ver_blob = build_version_info(version)?;
    append_res_record(&mut out, RT_VERSION, 1, &ver_blob)?;

    // Application manifest #1 for PerMonitorV2 DPI and long paths.
    let manifest_blob = build_manifest(version);
    append_res_record(&mut out, RT_MANIFEST, 1, manifest_blob.as_bytes())?;

    Ok(out)
}

/// Build the UTF-8 (no BOM) Win32 application manifest declaring `PerMonitorV2`
/// DPI awareness, long-path opt-in, and Windows 10/11 compatibility.
pub(crate) fn build_manifest(version: &str) -> String {
    let (maj, min, pat) = parse_semver(version);
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\">\n",
            "  <assemblyIdentity version=\"{maj}.{min}.{pat}.0\" processorArchitecture=\"*\" name=\"Timbre.Desktop\" type=\"win32\"/>\n",
            "  <description>Timbre Music Player</description>\n",
            "  <application xmlns=\"urn:schemas-microsoft-com:asm.v3\">\n",
            "    <windowsSettings>\n",
            "      <dpiAware xmlns=\"http://schemas.microsoft.com/SMI/2005/WindowsSettings\">true/pm</dpiAware>\n",
            "      <dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2</dpiAwareness>\n",
            "      <longPathAware xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">true</longPathAware>\n",
            "    </windowsSettings>\n",
            "  </application>\n",
            "  <compatibility xmlns=\"urn:schemas-microsoft-com:compatibility.v1\">\n",
            "    <application>\n",
            "      <supportedOS Id=\"{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}\"/>\n",
            "    </application>\n",
            "  </compatibility>\n",
            "</assembly>\n",
        ),
        maj = maj,
        min = min,
        pat = pat,
    )
}

fn append_res_record(
    out: &mut Vec<u8>,
    res_type: u16,
    res_id: u16,
    data: &[u8],
) -> Result<(), String> {
    let data_size = u32::try_from(data.len()).map_err(|_| "resource too large".to_owned())?;
    let header_size: u32 = 32;
    let lang_id: u16 = if res_type == 0 { 0 } else { 0x0409 };
    let mem_flags: u16 = if res_type == 0 { 0 } else { 0x0030 };

    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());
    out.extend_from_slice(&0xFFFF_u16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFF_u16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&mem_flags.to_le_bytes());
    out.extend_from_slice(&lang_id.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes()); // Version
    out.extend_from_slice(&0_u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    pad4(out);
    Ok(())
}

fn build_version_info(version: &str) -> Result<Vec<u8>, String> {
    let (maj, min, pat) = parse_semver(version);
    let ver_str = format!("{maj}.{min}.{pat}.0");

    let mut fixed = Vec::with_capacity(52);
    fixed.extend_from_slice(&0xFEEF_04BD_u32.to_le_bytes()); // dwSignature
    fixed.extend_from_slice(&0x0001_0000_u32.to_le_bytes()); // structure version
    fixed.extend_from_slice(&((u32::from(maj) << 16) | u32::from(min)).to_le_bytes());
    fixed.extend_from_slice(&(u32::from(pat) << 16).to_le_bytes());
    fixed.extend_from_slice(&((u32::from(maj) << 16) | u32::from(min)).to_le_bytes());
    fixed.extend_from_slice(&(u32::from(pat) << 16).to_le_bytes());
    fixed.extend_from_slice(&0x3F_u32.to_le_bytes()); // dwFileFlagsMask
    fixed.extend_from_slice(&0_u32.to_le_bytes()); // dwFileFlags
    fixed.extend_from_slice(&0x0004_0004_u32.to_le_bytes()); // VOS_NT_WINDOWS32
    fixed.extend_from_slice(&1_u32.to_le_bytes()); // VFT_APP
    fixed.extend_from_slice(&0_u32.to_le_bytes()); // dwFileSubtype
    fixed.extend_from_slice(&0_u32.to_le_bytes()); // dwFileDateMS
    fixed.extend_from_slice(&0_u32.to_le_bytes()); // dwFileDateLS

    let entries = [
        ("CompanyName", "Timbre"),
        ("FileDescription", "Timbre Music Player"),
        ("FileVersion", ver_str.as_str()),
        ("InternalName", "timbre-desktop"),
        ("OriginalFilename", "timbre-desktop.exe"),
        ("ProductName", "Timbre"),
        ("ProductVersion", ver_str.as_str()),
    ];
    let mut string_children = Vec::new();
    for (k, v) in entries {
        pad4(&mut string_children);
        string_children.extend_from_slice(&ver_string_node(k, v)?);
    }
    let string_table = ver_node("040904b0", 1, &[], &string_children)?;
    let string_file_info = ver_node("StringFileInfo", 1, &[], &string_table)?;

    let mut trans_val = Vec::with_capacity(4);
    trans_val.extend_from_slice(&0x0409_u16.to_le_bytes());
    trans_val.extend_from_slice(&0x04B0_u16.to_le_bytes());
    let translation = ver_node("Translation", 0, &trans_val, &[])?;
    let var_file_info = ver_node("VarFileInfo", 1, &[], &translation)?;

    let mut root_children = string_file_info;
    pad4(&mut root_children);
    root_children.extend_from_slice(&var_file_info);

    ver_node("VS_VERSION_INFO", 0, &fixed, &root_children)
}

fn ver_string_node(key: &str, value: &str) -> Result<Vec<u8>, String> {
    let utf16_val = utf16z(value);
    let words = u16::try_from(utf16_val.len() / 2).map_err(|_| "string too long".to_owned())?;
    let mut out = Vec::new();
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&words.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&utf16z(key));
    pad4(&mut out);
    out.extend_from_slice(&utf16_val);
    write_len_prefix(&mut out)?;
    Ok(out)
}

fn ver_node(key: &str, kind: u16, value: &[u8], children: &[u8]) -> Result<Vec<u8>, String> {
    let val_len = u16::try_from(value.len()).map_err(|_| "node value too long".to_owned())?;
    let mut out = Vec::new();
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&val_len.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&utf16z(key));
    pad4(&mut out);
    out.extend_from_slice(value);
    if !children.is_empty() {
        pad4(&mut out);
        out.extend_from_slice(children);
    }
    write_len_prefix(&mut out)?;
    Ok(out)
}

fn write_len_prefix(buf: &mut [u8]) -> Result<(), String> {
    let total = u16::try_from(buf.len()).map_err(|_| "version block overflow".to_owned())?;
    let bytes = total.to_le_bytes();
    let head = buf
        .get_mut(0..2)
        .ok_or_else(|| "version block too short".to_owned())?;
    head.copy_from_slice(&bytes);
    Ok(())
}

fn utf16z(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((s.len() + 1) * 2);
    for unit in s.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

fn pad4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn parse_semver(s: &str) -> (u16, u16, u16) {
    let mut parts = s.split('.').map(|p| {
        p.split('-')
            .next()
            .and_then(|n| n.parse::<u16>().ok())
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn read_u16(slice: &[u8], off: usize) -> Result<u16, String> {
    let bytes: [u8; 2] = slice
        .get(off..off + 2)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "short u16 read".to_owned())?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32(slice: &[u8], off: usize) -> Result<u32, String> {
    let bytes: [u8; 4] = slice
        .get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "short u32 read".to_owned())?;
    Ok(u32::from_le_bytes(bytes))
}
