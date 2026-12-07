use chrono::{DateTime, Datelike, Local, Timelike};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::tools;
use crate::Result;

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EXTRA_ID: u16 = 0x0001;

const FLAG_DATA_DESCRIPTOR: u16 = 0x0008;
const FLAG_UTF8: u16 = 0x0800;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

const ZIP64_U16_LIMIT: u64 = 0xFFFF;
const ZIP64_U32_LIMIT: u64 = 0xFFFF_FFFF;
const LOCAL_ZIP64_THRESHOLD: u64 = 0xF000_0000;
const IO_BUF_SIZE: usize = 64 * 1024;

const CRC32_TABLE: [u32; 256] = make_crc32_table();

const fn make_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

struct Crc32 {
    state: u32,
}

impl Crc32 {
    fn new() -> Self {
        Self { state: 0xFFFF_FFFF }
    }

    fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.state;
        for &byte in bytes {
            let index = ((crc ^ u32::from(byte)) & 0xFF) as usize;
            crc = (crc >> 8) ^ CRC32_TABLE[index];
        }
        self.state = crc;
    }

    fn finalize(self) -> u32 {
        !self.state
    }
}

struct CountingWriter<W> {
    inner: W,
    written: u64,
}

impl<W> CountingWriter<W> {
    fn new(inner: W) -> Self {
        Self { inner, written: 0 }
    }
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct CentralEntry {
    name: Vec<u8>,
    method: u16,
    mod_time: u16,
    mod_date: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_header_offset: u64,
    used_local_zip64: bool,
}

struct ParsedCentralEntry {
    method: u16,
    flags: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_header_offset: u64,
}

struct EocdInfo {
    entry_count: u64,
    cd_size: u64,
    cd_offset: u64,
}

pub fn create_zip_from_entries(zip_path: &Path, entries: &[(String, PathBuf)]) -> Result<()> {
    create_zip_with_mode(zip_path, entries, false)
}

pub fn create_zip_from_dir(source_dir: &Path, zip_path: &Path) -> Result<()> {
    let source_abs = tools::normalize_path(source_dir)?;
    if !source_abs.is_dir() {
        return Err(format!("ZIP source directory not found: {}", source_dir.display()).into());
    }
    let mut entries = Vec::new();
    collect_dir_files(&source_abs, &source_abs, &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    create_zip_from_entries(zip_path, &entries)
}

pub fn verify_zip_against_entries(
    zip_path: &Path,
    expected: &[(String, PathBuf)],
    expected_version: Option<&str>,
) -> Result<()> {
    let mut file = File::open(zip_path)
        .map_err(|err| format!("Failed to open ZIP {}: {err}", zip_path.display()))?;
    let eocd = read_eocd(&mut file)?;
    let cd_entries = read_central_directory(&mut file, &eocd)?;

    if cd_entries.len() != expected.len() {
        return Err(format!(
            "Incomplete ZIP archive {}: expected {} entries, found {}",
            zip_path.display(),
            expected.len(),
            cd_entries.len()
        )
        .into());
    }

    let mut seen_expected = HashSet::with_capacity(expected.len());
    let mut verified_version = false;

    for (raw_name, disk_path) in expected {
        let entry_name = normalize_entry_name(raw_name)?;
        if !seen_expected.insert(entry_name.clone()) {
            return Err(format!("Duplicate expected ZIP entry: {entry_name}").into());
        }
        let cd = cd_entries
            .get(&entry_name)
            .ok_or_else(|| format!("Missing entry in ZIP archive: {entry_name}"))?;

        let capture_version = expected_version.is_some() && entry_name == "VERSION";
        let (actual_sha256, version_bytes) =
            verify_single_entry(&mut file, &entry_name, cd, capture_version)?;
        let disk_sha256 = tools::sha256_file_hex(disk_path)?;
        if actual_sha256 != disk_sha256 {
            return Err(format!("ZIP entry differs from source: {entry_name}").into());
        }

        if let Some(expected_ver) = expected_version {
            if capture_version {
                let raw_bytes = version_bytes.unwrap_or_default();
                let stripped = raw_bytes
                    .strip_prefix(b"\xef\xbb\xbf")
                    .unwrap_or(&raw_bytes);
                let text = std::str::from_utf8(stripped)
                    .map_err(|err| format!("Invalid UTF-8 in ZIP VERSION entry: {err}"))?;
                if text.trim() != expected_ver {
                    return Err(format!(
                        "ZIP VERSION mismatch: expected {expected_ver}, found {}",
                        text.trim()
                    )
                    .into());
                }
                verified_version = true;
            }
        }
    }

    if expected_version.is_some() && !verified_version {
        return Err("ZIP archive is missing expected VERSION entry".into());
    }

    Ok(())
}

fn create_zip_with_mode(
    zip_path: &Path,
    entries: &[(String, PathBuf)],
    force_stored: bool,
) -> Result<()> {
    if let Some(parent) = zip_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let write_result = (|| -> Result<()> {
        let file = File::create(zip_path)
            .map_err(|err| format!("Failed to create ZIP {}: {err}", zip_path.display()))?;
        let mut writer = BufWriter::with_capacity(IO_BUF_SIZE, file);
        let mut central_entries = Vec::with_capacity(entries.len());
        let mut seen_names = HashSet::with_capacity(entries.len());

        for (raw_name, source_path) in entries {
            let entry_name = normalize_entry_name(raw_name)?;
            if !seen_names.insert(entry_name.clone()) {
                return Err(format!("Duplicate ZIP entry name: {entry_name}").into());
            }
            let record = write_single_entry(&mut writer, &entry_name, source_path, force_stored)?;
            central_entries.push(record);
        }

        write_central_directory_and_eocd(&mut writer, &central_entries)?;
        writer.flush()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(zip_path);
        return Err(err);
    }
    Ok(())
}

fn collect_dir_files(root: &Path, current: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let mut items = Vec::new();
    for entry in fs::read_dir(current)? {
        items.push(entry?.path());
    }
    items.sort();

    for path in items {
        let meta = fs::symlink_metadata(&path)?;
        if tools::is_reparse_point(&path)? {
            return Err(format!(
                "Reparse point not allowed in ZIP source: {}",
                path.display()
            )
            .into());
        }
        if meta.is_dir() {
            collect_dir_files(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| format!("Path escaped ZIP source root: {}", path.display()))?;
            let rel_str = rel
                .to_str()
                .ok_or_else(|| format!("Non-UTF-8 path in ZIP source: {}", path.display()))?
                .replace('\\', "/");
            out.push((rel_str, path));
        }
    }
    Ok(())
}

fn normalize_entry_name(name: &str) -> Result<String> {
    let normalized = name.replace('\\', "/");
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized.ends_with('/')
        || normalized.contains('\0')
        || normalized
            .split('/')
            .any(|part| part.is_empty() || part == "..")
    {
        return Err(format!("Unsafe or invalid ZIP entry path: {name}").into());
    }
    if normalized.len() > u16::MAX as usize {
        return Err(format!("ZIP entry path exceeds 65535 bytes: {name}").into());
    }
    Ok(normalized)
}

fn dos_datetime(path: &Path) -> (u16, u16) {
    let modified = fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .map(DateTime::<Local>::from);
    let Some(dt) = modified else {
        return (0, 0x0021);
    };
    let year = dt.year().clamp(1980, 2107) as u16;
    let month = dt.month().clamp(1, 12) as u16;
    let day = dt.day().clamp(1, 31) as u16;
    let hour = dt.hour().min(23) as u16;
    let minute = dt.minute().min(59) as u16;
    let second = (dt.second().min(59) / 2) as u16;
    let dos_time = (hour << 11) | (minute << 5) | second;
    let dos_date = ((year - 1980) << 9) | (month << 5) | day;
    (dos_time, dos_date)
}

fn write_single_entry(
    writer: &mut BufWriter<File>,
    entry_name: &str,
    source_path: &Path,
    force_stored: bool,
) -> Result<CentralEntry> {
    let mut input = BufReader::with_capacity(
        IO_BUF_SIZE,
        File::open(source_path)
            .map_err(|err| format!("Failed to open ZIP input {}: {err}", source_path.display()))?,
    );
    let meta = input.get_ref().metadata()?;
    let initial_len = meta.len();
    let (mod_time, mod_date) = dos_datetime(source_path);

    let name_bytes = entry_name.as_bytes();
    let method = if force_stored || initial_len == 0 {
        METHOD_STORED
    } else {
        METHOD_DEFLATE
    };
    let use_local_zip64 = initial_len >= LOCAL_ZIP64_THRESHOLD;
    let version_needed: u16 = if use_local_zip64 { 45 } else { 20 };
    let local_extra_len: u16 = if use_local_zip64 { 20 } else { 0 };

    writer.flush()?;
    let local_header_offset = writer.stream_position()?;

    // Write Local File Header with placeholder CRC and sizes.
    writer.write_all(&LOCAL_FILE_HEADER_SIG.to_le_bytes())?;
    writer.write_all(&version_needed.to_le_bytes())?;
    writer.write_all(&FLAG_UTF8.to_le_bytes())?;
    writer.write_all(&method.to_le_bytes())?;
    writer.write_all(&mod_time.to_le_bytes())?;
    writer.write_all(&mod_date.to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?; // CRC-32 placeholder
    let size_placeholder: u32 = if use_local_zip64 { 0xFFFF_FFFF } else { 0 };
    writer.write_all(&size_placeholder.to_le_bytes())?; // compressed size placeholder
    writer.write_all(&size_placeholder.to_le_bytes())?; // uncompressed size placeholder
    writer.write_all(&(name_bytes.len() as u16).to_le_bytes())?;
    writer.write_all(&local_extra_len.to_le_bytes())?;
    writer.write_all(name_bytes)?;
    if use_local_zip64 {
        writer.write_all(&ZIP64_EXTRA_ID.to_le_bytes())?;
        writer.write_all(&16u16.to_le_bytes())?;
        writer.write_all(&0u64.to_le_bytes())?; // uncompressed size placeholder
        writer.write_all(&0u64.to_le_bytes())?; // compressed size placeholder
    }

    let mut crc = Crc32::new();
    let mut uncomp_size: u64 = 0;
    let mut buf = vec![0u8; IO_BUF_SIZE];

    let comp_size = if method == METHOD_STORED {
        let mut counting = CountingWriter::new(&mut *writer);
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            uncomp_size = uncomp_size.saturating_add(n as u64);
            counting.write_all(&buf[..n])?;
        }
        counting.written
    } else {
        let counting = CountingWriter::new(&mut *writer);
        let mut encoder = DeflateEncoder::new(counting, Compression::best());
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            uncomp_size = uncomp_size.saturating_add(n as u64);
            encoder.write_all(&buf[..n])?;
        }
        let counting = encoder.finish()?;
        counting.written
    };

    let crc32 = crc.finalize();
    writer.flush()?;
    let end_offset = writer.stream_position()?;

    // Patch Local File Header CRC and sizes.
    if use_local_zip64 {
        writer.seek(SeekFrom::Start(local_header_offset + 14))?;
        writer.write_all(&crc32.to_le_bytes())?;
        writer.write_all(&0xFFFF_FFFFu32.to_le_bytes())?;
        writer.write_all(&0xFFFF_FFFFu32.to_le_bytes())?;
        let extra_payload_offset = local_header_offset + 30 + name_bytes.len() as u64 + 4;
        writer.seek(SeekFrom::Start(extra_payload_offset))?;
        writer.write_all(&uncomp_size.to_le_bytes())?;
        writer.write_all(&comp_size.to_le_bytes())?;
    } else {
        if uncomp_size >= ZIP64_U32_LIMIT || comp_size >= ZIP64_U32_LIMIT {
            return Err(
                format!("ZIP entry grew beyond 4 GiB during archival: {entry_name}").into(),
            );
        }
        writer.seek(SeekFrom::Start(local_header_offset + 14))?;
        writer.write_all(&crc32.to_le_bytes())?;
        writer.write_all(&(comp_size as u32).to_le_bytes())?;
        writer.write_all(&(uncomp_size as u32).to_le_bytes())?;
    }

    writer.flush()?;
    writer.seek(SeekFrom::Start(end_offset))?;

    Ok(CentralEntry {
        name: name_bytes.to_vec(),
        method,
        mod_time,
        mod_date,
        crc32,
        comp_size,
        uncomp_size,
        local_header_offset,
        used_local_zip64: use_local_zip64,
    })
}

fn write_central_directory_and_eocd(
    writer: &mut BufWriter<File>,
    entries: &[CentralEntry],
) -> Result<()> {
    writer.flush()?;
    let cd_offset = writer.stream_position()?;

    for entry in entries {
        let need_uncomp64 = entry.uncomp_size >= ZIP64_U32_LIMIT;
        let need_comp64 = entry.comp_size >= ZIP64_U32_LIMIT;
        let need_offset64 = entry.local_header_offset >= ZIP64_U32_LIMIT;

        let mut extra = Vec::new();
        if need_uncomp64 || need_comp64 || need_offset64 {
            let mut payload = Vec::with_capacity(24);
            if need_uncomp64 {
                payload.extend_from_slice(&entry.uncomp_size.to_le_bytes());
            }
            if need_comp64 {
                payload.extend_from_slice(&entry.comp_size.to_le_bytes());
            }
            if need_offset64 {
                payload.extend_from_slice(&entry.local_header_offset.to_le_bytes());
            }
            extra.extend_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
            extra.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            extra.extend_from_slice(&payload);
        }

        let version_needed: u16 = if !extra.is_empty() || entry.used_local_zip64 {
            45
        } else {
            20
        };
        let comp_32 = if need_comp64 {
            0xFFFF_FFFF
        } else {
            entry.comp_size as u32
        };
        let uncomp_32 = if need_uncomp64 {
            0xFFFF_FFFF
        } else {
            entry.uncomp_size as u32
        };
        let offset_32 = if need_offset64 {
            0xFFFF_FFFF
        } else {
            entry.local_header_offset as u32
        };

        writer.write_all(&CENTRAL_DIR_HEADER_SIG.to_le_bytes())?;
        writer.write_all(&version_needed.to_le_bytes())?; // version made by (MS-DOS)
        writer.write_all(&version_needed.to_le_bytes())?; // version needed
        writer.write_all(&FLAG_UTF8.to_le_bytes())?;
        writer.write_all(&entry.method.to_le_bytes())?;
        writer.write_all(&entry.mod_time.to_le_bytes())?;
        writer.write_all(&entry.mod_date.to_le_bytes())?;
        writer.write_all(&entry.crc32.to_le_bytes())?;
        writer.write_all(&comp_32.to_le_bytes())?;
        writer.write_all(&uncomp_32.to_le_bytes())?;
        writer.write_all(&(entry.name.len() as u16).to_le_bytes())?;
        writer.write_all(&(extra.len() as u16).to_le_bytes())?;
        writer.write_all(&0u16.to_le_bytes())?; // comment len
        writer.write_all(&0u16.to_le_bytes())?; // disk number start
        writer.write_all(&0u16.to_le_bytes())?; // internal file attributes
        writer.write_all(&0u32.to_le_bytes())?; // external file attributes
        writer.write_all(&offset_32.to_le_bytes())?;
        writer.write_all(&entry.name)?;
        writer.write_all(&extra)?;
    }

    writer.flush()?;
    let cd_end = writer.stream_position()?;
    let cd_size = cd_end - cd_offset;
    let entry_count = entries.len() as u64;

    let need_zip64_eocd = entry_count >= ZIP64_U16_LIMIT
        || cd_size >= ZIP64_U32_LIMIT
        || cd_offset >= ZIP64_U32_LIMIT;

    if need_zip64_eocd {
        let zip64_eocd_offset = cd_end;
        // ZIP64 End of Central Directory Record (56 bytes)
        writer.write_all(&ZIP64_EOCD_SIG.to_le_bytes())?;
        writer.write_all(&44u64.to_le_bytes())?;
        writer.write_all(&45u16.to_le_bytes())?; // version made by
        writer.write_all(&45u16.to_le_bytes())?; // version needed
        writer.write_all(&0u32.to_le_bytes())?; // disk number
        writer.write_all(&0u32.to_le_bytes())?; // disk with start of CD
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&cd_size.to_le_bytes())?;
        writer.write_all(&cd_offset.to_le_bytes())?;

        // ZIP64 End of Central Directory Locator (20 bytes)
        writer.write_all(&ZIP64_EOCD_LOCATOR_SIG.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?; // disk with zip64 EOCD
        writer.write_all(&zip64_eocd_offset.to_le_bytes())?;
        writer.write_all(&1u32.to_le_bytes())?; // total disks
    }

    // Standard End of Central Directory Record (22 bytes)
    writer.write_all(&EOCD_SIG.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // disk number
    writer.write_all(&0u16.to_le_bytes())?; // disk with CD
    writer.write_all(&(entry_count.min(ZIP64_U16_LIMIT) as u16).to_le_bytes())?;
    writer.write_all(&(entry_count.min(ZIP64_U16_LIMIT) as u16).to_le_bytes())?;
    writer.write_all(&(cd_size.min(ZIP64_U32_LIMIT) as u32).to_le_bytes())?;
    writer.write_all(&(cd_offset.min(ZIP64_U32_LIMIT) as u32).to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // comment length
    Ok(())
}

fn read_u16_le(slice: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([slice[offset], slice[offset + 1]])
}

fn read_u32_le(slice: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
    ])
}

fn read_u64_le(slice: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
        slice[offset + 4],
        slice[offset + 5],
        slice[offset + 6],
        slice[offset + 7],
    ])
}

fn read_eocd(file: &mut File) -> Result<EocdInfo> {
    let file_len = file.seek(SeekFrom::End(0))?;
    if file_len < 22 {
        return Err("ZIP file too small to contain EOCD".into());
    }
    let max_scan = (65535u64 + 22).min(file_len);
    let scan_start = file_len - max_scan;
    file.seek(SeekFrom::Start(scan_start))?;
    let mut tail = vec![0u8; max_scan as usize];
    file.read_exact(&mut tail)?;

    let mut found = None;
    for pos in (0..=tail.len() - 22).rev() {
        if read_u32_le(&tail, pos) == EOCD_SIG {
            let comment_len = usize::from(read_u16_le(&tail, pos + 20));
            if pos + 22 + comment_len == tail.len() {
                found = Some(pos);
                break;
            }
        }
    }
    let eocd_rel = found.ok_or("ZIP End of Central Directory record not found")?;
    let eocd_abs = scan_start + eocd_rel as u64;
    let disk_num = read_u16_le(&tail, eocd_rel + 4);
    let cd_disk = read_u16_le(&tail, eocd_rel + 6);
    if disk_num != 0 || cd_disk != 0 {
        return Err("Multi-disk ZIP archives are not supported".into());
    }

    let entries_disk = u64::from(read_u16_le(&tail, eocd_rel + 8));
    let entries_total = u64::from(read_u16_le(&tail, eocd_rel + 10));
    let cd_size = u64::from(read_u32_le(&tail, eocd_rel + 12));
    let cd_offset = u64::from(read_u32_le(&tail, eocd_rel + 16));

    let saturated = entries_disk == ZIP64_U16_LIMIT
        || entries_total == ZIP64_U16_LIMIT
        || cd_size == ZIP64_U32_LIMIT
        || cd_offset == ZIP64_U32_LIMIT;

    if eocd_abs >= 20 {
        file.seek(SeekFrom::Start(eocd_abs - 20))?;
        let mut locator = [0u8; 20];
        file.read_exact(&mut locator)?;
        if read_u32_le(&locator, 0) == ZIP64_EOCD_LOCATOR_SIG {
            let zip64_eocd_offset = read_u64_le(&locator, 8);
            file.seek(SeekFrom::Start(zip64_eocd_offset))?;
            let mut z64 = [0u8; 56];
            file.read_exact(&mut z64)?;
            if read_u32_le(&z64, 0) != ZIP64_EOCD_SIG {
                return Err("Invalid ZIP64 EOCD signature".into());
            }
            let z64_entries_disk = read_u64_le(&z64, 24);
            let z64_entries_total = read_u64_le(&z64, 32);
            let z64_cd_size = read_u64_le(&z64, 40);
            let z64_cd_offset = read_u64_le(&z64, 48);
            if z64_entries_disk != z64_entries_total {
                return Err("Mismatched ZIP64 entry counts".into());
            }
            return Ok(EocdInfo {
                entry_count: z64_entries_total,
                cd_size: z64_cd_size,
                cd_offset: z64_cd_offset,
            });
        }
    }

    if saturated {
        return Err("ZIP EOCD requires ZIP64 locator which is missing".into());
    }
    if entries_disk != entries_total {
        return Err("Mismatched ZIP entry counts".into());
    }

    Ok(EocdInfo {
        entry_count: entries_total,
        cd_size,
        cd_offset,
    })
}

fn parse_zip64_extra(
    extra: &[u8],
    uncomp_size: &mut u64,
    comp_size: &mut u64,
    local_offset: Option<&mut u64>,
) -> Result<()> {
    let mut pos = 0;
    while pos + 4 <= extra.len() {
        let header_id = read_u16_le(extra, pos);
        let data_size = usize::from(read_u16_le(extra, pos + 2));
        pos += 4;
        if pos + data_size > extra.len() {
            return Err("Truncated ZIP extra field".into());
        }
        if header_id == ZIP64_EXTRA_ID {
            let block = &extra[pos..pos + data_size];
            let mut cur = 0;
            if *uncomp_size == ZIP64_U32_LIMIT {
                if cur + 8 > block.len() {
                    return Err("Truncated ZIP64 uncompressed size".into());
                }
                *uncomp_size = read_u64_le(block, cur);
                cur += 8;
            }
            if *comp_size == ZIP64_U32_LIMIT {
                if cur + 8 > block.len() {
                    return Err("Truncated ZIP64 compressed size".into());
                }
                *comp_size = read_u64_le(block, cur);
                cur += 8;
            }
            if let Some(offset_ref) = local_offset {
                if *offset_ref == ZIP64_U32_LIMIT {
                    if cur + 8 > block.len() {
                        return Err("Truncated ZIP64 local header offset".into());
                    }
                    *offset_ref = read_u64_le(block, cur);
                }
            }
            return Ok(());
        }
        pos += data_size;
    }
    Ok(())
}

fn read_central_directory(
    file: &mut File,
    eocd: &EocdInfo,
) -> Result<HashMap<String, ParsedCentralEntry>> {
    let file_len = file.seek(SeekFrom::End(0))?;
    let cd_end = eocd
        .cd_offset
        .checked_add(eocd.cd_size)
        .ok_or("ZIP Central Directory offset overflow")?;
    if cd_end > file_len || eocd.cd_size > 256 * 1024 * 1024 {
        return Err("ZIP Central Directory bounds exceed archive length".into());
    }
    file.seek(SeekFrom::Start(eocd.cd_offset))?;
    let mut cd_buf = vec![0u8; eocd.cd_size as usize];
    file.read_exact(&mut cd_buf)?;

    let mut entries = HashMap::with_capacity(eocd.entry_count as usize);
    let mut pos = 0usize;

    for _ in 0..eocd.entry_count {
        if pos + 46 > cd_buf.len() {
            return Err("Truncated ZIP Central Directory entry".into());
        }
        if read_u32_le(&cd_buf, pos) != CENTRAL_DIR_HEADER_SIG {
            return Err("Invalid ZIP Central Directory header signature".into());
        }
        let flags = read_u16_le(&cd_buf, pos + 8);
        let method = read_u16_le(&cd_buf, pos + 10);
        let crc32 = read_u32_le(&cd_buf, pos + 16);
        let mut comp_size = u64::from(read_u32_le(&cd_buf, pos + 20));
        let mut uncomp_size = u64::from(read_u32_le(&cd_buf, pos + 24));
        let name_len = usize::from(read_u16_le(&cd_buf, pos + 28));
        let extra_len = usize::from(read_u16_le(&cd_buf, pos + 30));
        let comment_len = usize::from(read_u16_le(&cd_buf, pos + 32));
        let mut local_header_offset = u64::from(read_u32_le(&cd_buf, pos + 42));

        let variable_end = pos + 46 + name_len + extra_len + comment_len;
        if variable_end > cd_buf.len() {
            return Err("Truncated ZIP Central Directory metadata".into());
        }
        let name_bytes = &cd_buf[pos + 46..pos + 46 + name_len];
        let extra_bytes = &cd_buf[pos + 46 + name_len..pos + 46 + name_len + extra_len];

        let raw_name = std::str::from_utf8(name_bytes)
            .map_err(|err| format!("Invalid UTF-8 ZIP entry name: {err}"))?;
        let name = normalize_entry_name(raw_name)?;

        if comp_size == ZIP64_U32_LIMIT
            || uncomp_size == ZIP64_U32_LIMIT
            || local_header_offset == ZIP64_U32_LIMIT
        {
            parse_zip64_extra(
                extra_bytes,
                &mut uncomp_size,
                &mut comp_size,
                Some(&mut local_header_offset),
            )?;
        }

        if entries
            .insert(
                name.clone(),
                ParsedCentralEntry {
                    method,
                    flags,
                    crc32,
                    comp_size,
                    uncomp_size,
                    local_header_offset,
                },
            )
            .is_some()
        {
            return Err(format!("Duplicate entry in ZIP Central Directory: {name}").into());
        }

        pos = variable_end;
    }

    if pos != cd_buf.len() {
        return Err("ZIP Central Directory size does not match parsed entries".into());
    }

    Ok(entries)
}

fn verify_single_entry(
    file: &mut File,
    entry_name: &str,
    cd: &ParsedCentralEntry,
    capture_bytes: bool,
) -> Result<(String, Option<Vec<u8>>)> {
    file.seek(SeekFrom::Start(cd.local_header_offset))?;
    let mut header = [0u8; 30];
    file.read_exact(&mut header)?;
    if read_u32_le(&header, 0) != LOCAL_FILE_HEADER_SIG {
        return Err(format!("Invalid ZIP local header signature for {entry_name}").into());
    }
    let local_flags = read_u16_le(&header, 6);
    let local_method = read_u16_le(&header, 8);
    if local_method != cd.method {
        return Err(format!("ZIP compression method mismatch for {entry_name}").into());
    }
    let local_crc = read_u32_le(&header, 14);
    let local_comp = u64::from(read_u32_le(&header, 18));
    let local_uncomp = u64::from(read_u32_le(&header, 22));
    let local_name_len = usize::from(read_u16_le(&header, 26));
    let local_extra_len = usize::from(read_u16_le(&header, 28));

    let mut local_name = vec![0u8; local_name_len];
    file.read_exact(&mut local_name)?;
    let mut local_extra = vec![0u8; local_extra_len];
    file.read_exact(&mut local_extra)?;

    if (local_flags & FLAG_DATA_DESCRIPTOR) == 0 && (cd.flags & FLAG_DATA_DESCRIPTOR) == 0 {
        if local_crc != cd.crc32 {
            return Err(format!("ZIP local CRC header mismatch for {entry_name}").into());
        }
        let mut resolved_comp = local_comp;
        let mut resolved_uncomp = local_uncomp;
        if resolved_comp == ZIP64_U32_LIMIT || resolved_uncomp == ZIP64_U32_LIMIT {
            parse_zip64_extra(&local_extra, &mut resolved_uncomp, &mut resolved_comp, None)?;
        }
        if resolved_comp != cd.comp_size || resolved_uncomp != cd.uncomp_size {
            return Err(format!("ZIP local size header mismatch for {entry_name}").into());
        }
    }

    let mut crc = Crc32::new();
    let mut sha = Sha256::new();
    let mut total_uncompressed: u64 = 0;
    let mut captured = capture_bytes.then(Vec::new);
    let mut buf = vec![0u8; IO_BUF_SIZE];

    match cd.method {
        METHOD_STORED => {
            if cd.comp_size != cd.uncomp_size {
                return Err(format!("ZIP Stored entry size mismatch for {entry_name}").into());
            }
            let mut limited = file.take(cd.comp_size);
            loop {
                let n = limited.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                crc.update(&buf[..n]);
                sha.update(&buf[..n]);
                total_uncompressed = total_uncompressed.saturating_add(n as u64);
                if let Some(ref mut cap) = captured {
                    if cap.len() + n <= 4096 {
                        cap.extend_from_slice(&buf[..n]);
                    }
                }
            }
        }
        METHOD_DEFLATE => {
            let limited = file.take(cd.comp_size);
            let mut decoder = DeflateDecoder::new(limited);
            loop {
                let n = decoder.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                crc.update(&buf[..n]);
                sha.update(&buf[..n]);
                total_uncompressed = total_uncompressed.saturating_add(n as u64);
                if let Some(ref mut cap) = captured {
                    if cap.len() + n <= 4096 {
                        cap.extend_from_slice(&buf[..n]);
                    }
                }
            }
            if decoder.total_out() != cd.uncomp_size {
                return Err(format!("ZIP Deflate length mismatch for {entry_name}").into());
            }
        }
        other => {
            return Err(
                format!("Unsupported ZIP compression method {other} for {entry_name}").into(),
            );
        }
    }

    if total_uncompressed != cd.uncomp_size {
        return Err(format!(
            "ZIP uncompressed length mismatch for {entry_name}: expected {}, got {total_uncompressed}",
            cd.uncomp_size
        )
        .into());
    }
    let actual_crc = crc.finalize();
    if actual_crc != cd.crc32 {
        return Err(format!(
            "ZIP CRC-32 mismatch for {entry_name}: expected {:08x}, got {:08x}",
            cd.crc32, actual_crc
        )
        .into());
    }

    let actual_sha256 = format!("{:x}", sha.finalize());
    Ok((actual_sha256, captured))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaixin-zip-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trip_ascii_chinese_empty_and_compressible() {
        let dir = make_temp_dir("roundtrip");
        let src = dir.join("src");
        fs::create_dir_all(src.join("中文目录")).unwrap();
        fs::create_dir_all(src.join("nested/sub")).unwrap();

        let version_path = src.join("VERSION");
        let empty_path = src.join("empty.txt");
        let chinese_path = src.join("中文目录/开心词库.txt");
        let big_path = src.join("nested/sub/large.dat");

        fs::write(&version_path, "2026.1203.1200\n").unwrap();
        fs::write(&empty_path, b"").unwrap();
        fs::write(&chinese_path, "你好世界，开心输入法！\n").unwrap();
        let big_data = b"kaixin-input-method-compressible-payload-0123456789\n".repeat(4000);
        fs::write(&big_path, &big_data).unwrap();

        let entries = vec![
            ("VERSION".to_owned(), version_path.clone()),
            ("empty.txt".to_owned(), empty_path.clone()),
            ("中文目录\\开心词库.txt".to_owned(), chinese_path.clone()),
            ("nested/sub/large.dat".to_owned(), big_path.clone()),
        ];

        let zip_path = dir.join("out.zip");
        create_zip_from_entries(&zip_path, &entries).unwrap();
        // Deflate should compress the ~200 KB payload well below its raw size.
        assert!(fs::metadata(&zip_path).unwrap().len() < (big_data.len() as u64) / 10);

        verify_zip_against_entries(&zip_path, &entries, Some("2026.1203.1200")).unwrap();
        assert!(verify_zip_against_entries(&zip_path, &entries, Some("2026.1203.9999")).is_err());

        // Also test Stored method for non-empty files.
        let stored_zip = dir.join("stored.zip");
        create_zip_with_mode(&stored_zip, &entries, true).unwrap();
        verify_zip_against_entries(&stored_zip, &entries, Some("2026.1203.1200")).unwrap();

        // Also test create_zip_from_dir.
        let dir_zip = dir.join("from_dir.zip");
        create_zip_from_dir(&src, &dir_zip).unwrap();
        verify_zip_against_entries(&dir_zip, &entries, Some("2026.1203.1200")).unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_corruption_and_missing_entries() {
        let dir = make_temp_dir("corrupt");
        let f1 = dir.join("a.txt");
        let f2 = dir.join("b.txt");
        fs::write(&f1, "hello world repeated ".repeat(200)).unwrap();
        fs::write(&f2, "second file content").unwrap();

        let entries = vec![
            ("a.txt".to_owned(), f1.clone()),
            ("b.txt".to_owned(), f2.clone()),
        ];
        let zip_path = dir.join("test.zip");
        create_zip_from_entries(&zip_path, &entries).unwrap();

        // Missing entry in expected list (archive has extra entry).
        assert!(verify_zip_against_entries(&zip_path, &entries[..1], None).is_err());

        // Expected entry missing from archive.
        let f3 = dir.join("c.txt");
        fs::write(&f3, "extra").unwrap();
        let mismatched = vec![
            ("a.txt".to_owned(), f1.clone()),
            ("c.txt".to_owned(), f3.clone()),
        ];
        assert!(verify_zip_against_entries(&zip_path, &mismatched, None).is_err());

        // Corrupt compressed payload byte inside ZIP.
        let mut raw = fs::read(&zip_path).unwrap();
        // Flip a byte shortly after the first local header (30 + 5 bytes = 35).
        raw[40] ^= 0xFF;
        let bad_zip = dir.join("bad.zip");
        fs::write(&bad_zip, &raw).unwrap();
        assert!(verify_zip_against_entries(&bad_zip, &entries, None).is_err());

        // Modify disk file after archiving -> SHA-256 mismatch.
        fs::write(&f2, "modified file content").unwrap();
        assert!(verify_zip_against_entries(&zip_path, &entries, None).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_zip64_extra_field_correctly() {
        let mut extra = Vec::new();
        extra.extend_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
        extra.extend_from_slice(&24u16.to_le_bytes());
        extra.extend_from_slice(&5_000_000_000u64.to_le_bytes());
        extra.extend_from_slice(&4_500_000_000u64.to_le_bytes());
        extra.extend_from_slice(&6_000_000_000u64.to_le_bytes());

        let mut uncomp = ZIP64_U32_LIMIT;
        let mut comp = ZIP64_U32_LIMIT;
        let mut offset = ZIP64_U32_LIMIT;
        parse_zip64_extra(&extra, &mut uncomp, &mut comp, Some(&mut offset)).unwrap();
        assert_eq!(uncomp, 5_000_000_000);
        assert_eq!(comp, 4_500_000_000);
        assert_eq!(offset, 6_000_000_000);
    }
}
