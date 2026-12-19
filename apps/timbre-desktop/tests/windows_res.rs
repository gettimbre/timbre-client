//! Unit tests for the pure-std Win32 `.res` and manifest builders in `build.rs`.

#[path = "../build.rs"]
#[expect(
    dead_code,
    clippy::print_stdout,
    reason = "tests exercise build_manifest and build_res directly without running main"
)]
mod build_script;

const ICO: &[u8] = include_bytes!("../assets/timbre.ico");

#[derive(Debug)]
struct ResEntry<'a> {
    res_type: u16,
    res_id: u16,
    data: &'a [u8],
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(off..off.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(off..off.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn parse_res(bytes: &[u8]) -> Result<Vec<ResEntry<'_>>, String> {
    let mut entries = Vec::new();
    let mut off = 0usize;
    while off < bytes.len() {
        assert_eq!(off % 4, 0, "record at {off} must be 4-byte aligned");
        let data_size = usize::try_from(read_u32_le(bytes, off).ok_or("missing data_size")?)
            .map_err(|e| e.to_string())?;
        let header_size =
            usize::try_from(read_u32_le(bytes, off + 4).ok_or("missing header_size")?)
                .map_err(|e| e.to_string())?;
        assert_eq!(header_size, 32, "expected standard 32-byte header");
        let type_marker = read_u16_le(bytes, off + 8).ok_or("missing type_marker")?;
        let res_type = read_u16_le(bytes, off + 10).ok_or("missing res_type")?;
        let id_marker = read_u16_le(bytes, off + 12).ok_or("missing id_marker")?;
        let res_id = read_u16_le(bytes, off + 14).ok_or("missing res_id")?;
        assert_eq!(type_marker, 0xFFFF);
        assert_eq!(id_marker, 0xFFFF);
        let start = off + header_size;
        let end = start + data_size;
        let data = bytes
            .get(start..end)
            .ok_or("record payload out of bounds")?;
        entries.push(ResEntry {
            res_type,
            res_id,
            data,
        });
        off = (end + 3) & !3;
    }
    assert_eq!(off, bytes.len(), "trailing unaligned bytes");
    Ok(entries)
}

#[test]
fn build_manifest_declares_per_monitor_v2_long_paths_and_win10_11() {
    let ver = env!("CARGO_PKG_VERSION");
    let xml = build_script::build_manifest(ver);
    assert!(!xml.starts_with('\u{feff}'), "manifest must not have a BOM");
    assert!(xml.contains(&format!("version=\"{ver}.0\"")));
    assert!(xml.contains(
        "<dpiAware xmlns=\"http://schemas.microsoft.com/SMI/2005/WindowsSettings\">true/pm</dpiAware>"
    ));
    assert!(xml.contains(
        "<dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2</dpiAwareness>"
    ));
    assert!(xml.contains(
        "<longPathAware xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">true</longPathAware>"
    ));
    assert!(xml.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"));
}

#[test]
fn build_res_contains_aligned_group_icon_version_and_manifest_records() -> Result<(), String> {
    let ver = env!("CARGO_PKG_VERSION");
    let res = build_script::build_res(ICO, ver)?;
    assert_eq!(res.len() % 4, 0, "res output must be 4-byte aligned");
    let entries = parse_res(&res)?;

    assert!(entries.iter().any(|e| e.res_type == 0 && e.res_id == 0));
    assert!(entries.iter().any(|e| e.res_type == 14 && e.res_id == 1));
    assert!(entries.iter().any(|e| e.res_type == 16 && e.res_id == 1));

    let manifest = entries
        .iter()
        .find(|e| e.res_type == 24 && e.res_id == 1)
        .ok_or("RT_MANIFEST #1 missing")?;
    let xml = std::str::from_utf8(manifest.data).map_err(|e| e.to_string())?;
    assert!(xml.contains("PerMonitorV2"));
    assert!(xml.contains(&format!("version=\"{ver}.0\"")));
    Ok(())
}
