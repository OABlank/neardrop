use std::path::PathBuf;

use chrono::{Datelike, Timelike};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// One stored (uncompressed) member. `name` is already a safe zip path.
pub struct ZipInput {
    pub name: String,
    pub path: PathBuf,
}

pub async fn write_stored_zip<W: AsyncWrite + Unpin>(
    w: &mut W,
    files: &[ZipInput],
) -> std::io::Result<()> {
    let mut metas = Vec::with_capacity(files.len());
    let mut offset: u64 = 0;
    for file in files {
        let (crc, size) = crc_file(&file.path).await?;
        let zip64 = size > u32::MAX as u64 || offset > u32::MAX as u64;
        let header = local_header(&file.name, crc, size, zip64);
        w.write_all(&header).await?;
        offset += header.len() as u64;
        let mut f = tokio::fs::File::open(&file.path).await?;
        let copied = tokio::io::copy(&mut f, w).await?;
        if copied != size {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "file changed while zipping",
            ));
        }
        offset += copied;
        metas.push(Meta {
            name: file.name.clone(),
            crc,
            size,
            offset: offset - copied - header.len() as u64,
            zip64,
        });
    }
    let cd_start = offset;
    let mut cd = Vec::new();
    let mut any_zip64 = false;
    for m in &metas {
        if m.zip64 || m.offset > u32::MAX as u64 {
            any_zip64 = true;
        }
        cd.extend(central_header(m));
    }
    w.write_all(&cd).await?;
    offset += cd.len() as u64;
    if any_zip64 || metas.len() > u16::MAX as usize || cd_start > u32::MAX as u64 {
        let eocd64 = zip64_eocd(metas.len() as u64, cd.len() as u64, cd_start);
        w.write_all(&eocd64).await?;
        let locator = zip64_locator(offset);
        w.write_all(&locator).await?;
        w.write_all(&eocd(0xFFFF, 0xFFFFFFFF, 0xFFFFFFFF)).await?;
    } else {
        w.write_all(&eocd(metas.len() as u16, cd.len() as u32, cd_start as u32))
            .await?;
    }
    Ok(())
}

struct Meta {
    name: String,
    crc: u32,
    size: u64,
    offset: u64,
    zip64: bool,
}

async fn crc_file(path: &std::path::Path) -> std::io::Result<(u32, u64)> {
    let mut f = tokio::fs::File::open(path).await?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hasher.finalize(), size))
}

fn dos_time() -> (u16, u16) {
    let now = chrono::Local::now();
    let year = (now.year().clamp(1980, 2107) - 1980) as u16;
    let date = (year << 9) | ((now.month() as u16) << 5) | (now.day() as u16);
    let time =
        ((now.hour() as u16) << 11) | ((now.minute() as u16) << 5) | ((now.second() as u16) / 2);
    (time, date)
}

/// General-purpose bit 11: UTF-8 names.
const FLAG_UTF8: u16 = 1 << 11;

fn local_header(name: &str, crc: u32, size: u64, zip64: bool) -> Vec<u8> {
    let name_bytes = name.as_bytes();
    let (time, date) = dos_time();
    let extra = if zip64 {
        zip64_extra(size, size, None)
    } else {
        Vec::new()
    };
    let mut h = Vec::with_capacity(30 + name_bytes.len() + extra.len());
    h.extend_from_slice(&0x04034b50u32.to_le_bytes());
    let ver = if zip64 { 45u16 } else { 20 };
    h.extend_from_slice(&ver.to_le_bytes());
    h.extend_from_slice(&FLAG_UTF8.to_le_bytes());
    h.extend_from_slice(&0u16.to_le_bytes()); // store
    h.extend_from_slice(&time.to_le_bytes());
    h.extend_from_slice(&date.to_le_bytes());
    h.extend_from_slice(&crc.to_le_bytes());
    if zip64 {
        h.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
        h.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
    } else {
        h.extend_from_slice(&(size as u32).to_le_bytes());
        h.extend_from_slice(&(size as u32).to_le_bytes());
    }
    h.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    h.extend_from_slice(&(extra.len() as u16).to_le_bytes());
    h.extend_from_slice(name_bytes);
    h.extend_from_slice(&extra);
    h
}

fn central_header(m: &Meta) -> Vec<u8> {
    let name = m.name.as_bytes();
    let offset_zip64 = m.offset > u32::MAX as u64;
    let zip64 = m.zip64 || offset_zip64;
    let extra = if zip64 {
        zip64_extra(m.size, m.size, offset_zip64.then_some(m.offset))
    } else {
        Vec::new()
    };
    let (time, date) = dos_time();
    let mut h = Vec::with_capacity(46 + name.len() + extra.len());
    h.extend_from_slice(&0x02014b50u32.to_le_bytes());
    let ver = if zip64 { 45u16 } else { 20 };
    h.extend_from_slice(&ver.to_le_bytes()); // version made by
    h.extend_from_slice(&ver.to_le_bytes());
    h.extend_from_slice(&FLAG_UTF8.to_le_bytes());
    h.extend_from_slice(&0u16.to_le_bytes());
    h.extend_from_slice(&time.to_le_bytes());
    h.extend_from_slice(&date.to_le_bytes());
    h.extend_from_slice(&m.crc.to_le_bytes());
    if m.zip64 {
        h.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
        h.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
    } else {
        h.extend_from_slice(&(m.size as u32).to_le_bytes());
        h.extend_from_slice(&(m.size as u32).to_le_bytes());
    }
    h.extend_from_slice(&(name.len() as u16).to_le_bytes());
    h.extend_from_slice(&(extra.len() as u16).to_le_bytes());
    h.extend_from_slice(&0u16.to_le_bytes()); // comment
    h.extend_from_slice(&0u16.to_le_bytes()); // disk
    h.extend_from_slice(&0u16.to_le_bytes()); // internal
    h.extend_from_slice(&0u32.to_le_bytes()); // external
    if offset_zip64 {
        h.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
    } else {
        h.extend_from_slice(&(m.offset as u32).to_le_bytes());
    }
    h.extend_from_slice(name);
    h.extend_from_slice(&extra);
    h
}

/// ZIP64 extra: uncompressed, compressed, optional local-header offset.
fn zip64_extra(uncomp: u64, comp: u64, offset: Option<u64>) -> Vec<u8> {
    let data_len = 16 + if offset.is_some() { 8 } else { 0 };
    let mut e = Vec::with_capacity(4 + data_len);
    e.extend_from_slice(&0x0001u16.to_le_bytes());
    e.extend_from_slice(&(data_len as u16).to_le_bytes());
    e.extend_from_slice(&uncomp.to_le_bytes());
    e.extend_from_slice(&comp.to_le_bytes());
    if let Some(off) = offset {
        e.extend_from_slice(&off.to_le_bytes());
    }
    e
}

fn eocd(entries: u16, cd_size: u32, cd_offset: u32) -> [u8; 22] {
    let mut b = [0u8; 22];
    b[0..4].copy_from_slice(&0x06054b50u32.to_le_bytes());
    b[8..10].copy_from_slice(&entries.to_le_bytes());
    b[10..12].copy_from_slice(&entries.to_le_bytes());
    b[12..16].copy_from_slice(&cd_size.to_le_bytes());
    b[16..20].copy_from_slice(&cd_offset.to_le_bytes());
    b
}

fn zip64_eocd(entries: u64, cd_size: u64, cd_offset: u64) -> Vec<u8> {
    let mut b = Vec::with_capacity(56);
    b.extend_from_slice(&0x06064b50u32.to_le_bytes());
    b.extend_from_slice(&44u64.to_le_bytes()); // size of the rest of this record
    b.extend_from_slice(&45u16.to_le_bytes());
    b.extend_from_slice(&45u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&entries.to_le_bytes());
    b.extend_from_slice(&entries.to_le_bytes());
    b.extend_from_slice(&cd_size.to_le_bytes());
    b.extend_from_slice(&cd_offset.to_le_bytes());
    b
}

fn zip64_locator(eocd64_offset: u64) -> [u8; 20] {
    let mut b = [0u8; 20];
    b[0..4].copy_from_slice(&0x07064b50u32.to_le_bytes());
    b[8..16].copy_from_slice(&eocd64_offset.to_le_bytes());
    b[16..20].copy_from_slice(&1u32.to_le_bytes());
    b
}

/// Read stored members from local headers. Used by tests; ignores the central directory.
pub fn read_stored_members(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 30 <= data.len() {
        let sig = u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        if sig != 0x04034b50 {
            break;
        }
        let method = u16::from_le_bytes(data[i + 8..i + 10].try_into().unwrap());
        assert_eq!(method, 0, "only store");
        let comp_size = u32::from_le_bytes(data[i + 18..i + 22].try_into().unwrap());
        let name_len = u16::from_le_bytes(data[i + 26..i + 28].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(data[i + 28..i + 30].try_into().unwrap()) as usize;
        let name = String::from_utf8(data[i + 30..i + 30 + name_len].to_vec()).unwrap();
        let extra = &data[i + 30 + name_len..i + 30 + name_len + extra_len];
        let size = if comp_size == 0xFFFFFFFF {
            zip64_size_from_extra(extra)
        } else {
            comp_size as u64
        };
        let start = i + 30 + name_len + extra_len;
        let end = start + size as usize;
        out.push((name, data[start..end].to_vec()));
        i = end;
    }
    assert!(
        data.windows(4).any(|w| w == [0x50, 0x4b, 0x05, 0x06]),
        "missing EOCD"
    );
    out
}

fn zip64_size_from_extra(extra: &[u8]) -> u64 {
    let mut i = 0;
    while i + 4 <= extra.len() {
        let id = u16::from_le_bytes(extra[i..i + 2].try_into().unwrap());
        let len = u16::from_le_bytes(extra[i + 2..i + 4].try_into().unwrap()) as usize;
        if id == 0x0001 && len >= 8 {
            return u64::from_le_bytes(extra[i + 4..i + 12].try_into().unwrap());
        }
        i += 4 + len;
    }
    panic!("missing zip64 extra");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_unicode_and_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("привет.txt");
        let b = dir.path().join("b.bin");
        std::fs::write(&a, "привет").unwrap();
        std::fs::write(&b, vec![1, 2, 3, 4, 5]).unwrap();
        let mut cursor = std::io::Cursor::new(Vec::new());
        write_stored_zip(
            &mut cursor,
            &[
                ZipInput {
                    name: "привет.txt".into(),
                    path: a,
                },
                ZipInput {
                    name: "dir/b.bin".into(),
                    path: b,
                },
            ],
        )
        .await
        .unwrap();
        let bytes = cursor.into_inner();
        let files = read_stored_members(&bytes);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].0, "привет.txt");
        assert_eq!(files[0].1, "привет".as_bytes());
        assert_eq!(files[1].0, "dir/b.bin");
        assert_eq!(files[1].1, vec![1, 2, 3, 4, 5]);
    }
}
