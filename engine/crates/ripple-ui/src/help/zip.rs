//! A minimal ZIP writer (stored, no compression), the page's `app/web/lite/zip.js` in Rust: a
//! problem report is one zip, the same files in the same layout as the page makes. Written from
//! PKWARE's APPNOTE.TXT; names in UTF-8.

/// A file to put in a zip.
pub struct File {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (n, x) in t.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *x = c;
    }
    t
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let t = crc_table();
    let mut c = 0xffff_ffffu32;
    for b in bytes {
        c = t[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

/// A date and time as the zip writes them: (year, month 1-12, day, hour, minute, second).
pub type When = (i32, u32, u32, u32, u32, u32);

/// The files as a stored zip. Names that repeat get " 2", " 3".
pub fn zip(files: &[File], when: When) -> Vec<u8> {
    let (y, mo, d, h, mi, s) = when;
    let time = ((h << 11) | (mi << 5) | (s >> 1)) as u16;
    let day = ((((y - 1980).max(0) as u32) << 9) | (mo << 5) | d) as u16;
    let mut seen = std::collections::HashSet::new();
    let entries: Vec<(Vec<u8>, &[u8], u32)> = files
        .iter()
        .map(|f| {
            let mut name = f.name.clone();
            let mut n = 2;
            while seen.contains(&name.to_lowercase()) {
                name = match f.name.rfind('.') {
                    Some(i) => format!("{} {n}{}", &f.name[..i], &f.name[i..]),
                    None => format!("{} {n}", f.name),
                };
                n += 1;
            }
            seen.insert(name.to_lowercase());
            (name.into_bytes(), f.bytes.as_slice(), crc32(&f.bytes))
        })
        .collect();
    let mut out = Vec::new();
    let head = |out: &mut Vec<u8>, e: &(Vec<u8>, &[u8], u32), central: Option<u32>| {
        out.extend_from_slice(
            &(if central.is_some() {
                0x0201_4b50u32
            } else {
                0x0403_4b50
            })
            .to_le_bytes(),
        );
        if central.is_some() {
            out.extend_from_slice(&20u16.to_le_bytes()); // made by
        }
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&time.to_le_bytes());
        out.extend_from_slice(&day.to_le_bytes());
        out.extend_from_slice(&e.2.to_le_bytes());
        out.extend_from_slice(&(e.1.len() as u32).to_le_bytes());
        out.extend_from_slice(&(e.1.len() as u32).to_le_bytes());
        out.extend_from_slice(&(e.0.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        if let Some(offset) = central {
            out.extend_from_slice(&0u16.to_le_bytes()); // comment
            out.extend_from_slice(&0u16.to_le_bytes()); // disk
            out.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
            out.extend_from_slice(&0u32.to_le_bytes()); // external attributes
            out.extend_from_slice(&offset.to_le_bytes());
        }
        out.extend_from_slice(&e.0);
    };
    let mut offsets = Vec::new();
    for e in &entries {
        offsets.push(out.len() as u32);
        head(&mut out, e, None);
        out.extend_from_slice(e.1);
    }
    let cd_start = out.len() as u32;
    for (e, o) in entries.iter().zip(&offsets) {
        head(&mut out, e, Some(*o));
    }
    let cd_size = out.len() as u32 - cd_start;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// A stored zip's files back (tests): (name, bytes, crc).
pub fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>, u32)> {
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]) as usize;
    let u32_at =
        |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let mut out = Vec::new();
    let mut at = 0;
    while at + 30 <= bytes.len() && u32_at(at) == 0x0403_4b50 {
        let len = u32_at(at + 18) as usize;
        let name_len = u16_at(at + 26);
        let extra = u16_at(at + 28);
        let name = String::from_utf8_lossy(&bytes[at + 30..at + 30 + name_len]).into_owned();
        let start = at + 30 + name_len + extra;
        out.push((name, bytes[start..start + len].to_vec(), u32_at(at + 14)));
        at = start + len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_is_the_standard_one() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn zips_and_reads_back_with_repeated_names_numbered() {
        let files = vec![
            File {
                name: "a.txt".into(),
                bytes: b"hello".to_vec(),
            },
            File {
                name: "A.txt".into(),
                bytes: b"again".to_vec(),
            },
            File {
                name: "song.ripple".into(),
                bytes: vec![0, 1, 2],
            },
        ];
        let z = zip(&files, (2026, 12, 22, 14, 5, 0));
        let back = unzip(&z);
        assert_eq!(back.len(), 3);
        assert_eq!(back[0].0, "a.txt");
        assert_eq!(back[1].0, "A 2.txt");
        assert_eq!(back[1].1, b"again");
        assert_eq!(back[2].2, crc32(&[0, 1, 2]));
        // The end of central directory record closes it.
        assert_eq!(
            &z[z.len() - 22..z.len() - 18],
            &0x0605_4b50u32.to_le_bytes()
        );
    }
}
