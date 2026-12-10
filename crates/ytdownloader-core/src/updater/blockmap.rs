use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use fastcdc::v2020::StreamCDC;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{MAX_METADATA, MAX_PAYLOAD, hex_digest};

const VERSION: u32 = 1;
const MIN_CHUNK: u32 = 16 * 1024;
const AVG_CHUNK: u32 = 32 * 1024;
const MAX_CHUNK: u32 = 128 * 1024;
const MAX_RANGES: usize = 32;

#[derive(Deserialize, Serialize)]
struct BlockMap {
    version: u32,
    blocks: Vec<(u64, String)>,
}

fn chunks(
    source: &mut File,
) -> Result<impl Iterator<Item = Result<(u64, u64, String), String>> + '_, String> {
    let metadata = source.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || !(1..=MAX_PAYLOAD).contains(&metadata.len()) {
        return Err("Invalid block map source file or size".into());
    }
    let bounded = source.take(MAX_PAYLOAD + 1);
    Ok(
        StreamCDC::new(
            bounded,
            MIN_CHUNK as usize,
            AVG_CHUNK as usize,
            MAX_CHUNK as usize,
        ).map(|result| {
            let chunk = result.map_err(|e| e.to_string())?;
            let size = chunk.length as u64;
            if chunk.offset + size > MAX_PAYLOAD {
                return Err("Block map source exceeded the package size limit".into());
            }
            Ok((
                chunk.offset,
                size,
                hex_digest(Sha256::digest(&chunk.data)),
            ))
        }),
    )
}

/// Generates the release block map using the same chunking as the updater.
pub fn write_block_map(package: &Path, output: &Path) -> Result<(), String> {
    let mut source = File::open(package).map_err(|e| e.to_string())?;
    let blocks = chunks(&mut source)?
        .map(|result| result.map(|(_, size, hash)| (size, hash)))
        .collect::<Result<Vec<_>, _>>()?;
    let size = source.metadata().map_err(|e| e.to_string())?.len();
    let map = BlockMap {
        version: VERSION,
        blocks,
    };
    map.validate(size)?;
    let bytes = serde_json::to_vec(&map).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_METADATA {
        return Err("Update block map is too large".into());
    }
    std::fs::write(output, bytes).map_err(|e| e.to_string())
}

impl BlockMap {
    fn validate(&self, size: u64) -> Result<(), String> {
        if self.version != VERSION
            || self.blocks.is_empty()
            || self.blocks.iter().enumerate().any(|(index, (size, hash))| {
                let min = if index + 1 == self.blocks.len() {
                    1
                } else {
                    u64::from(MIN_CHUNK)
                };
                !(min..=u64::from(MAX_CHUNK)).contains(size)
                    || hash.len() != 64
                    || !hash
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            || self.blocks.iter().map(|(size, _)| size).sum::<u64>() != size
        {
            return Err("Invalid update block map".into());
        }
        Ok(())
    }
}

struct Segment {
    local_offset: Option<u64>,
    size: u64,
}

pub(super) fn reconstruct(
    mut source: File,
    map: &[u8],
    target_size: u64,
    sink: &mut File,
    progress: &mut dyn FnMut(u8),
    mut fetch_range: impl FnMut(Range<u64>, &mut File, u64) -> Result<(), String>,
) -> Result<(), String> {
    let map_size = map.len() as u64;
    let map: BlockMap = serde_json::from_slice(map).map_err(|e| e.to_string())?;
    map.validate(target_size)?;
    let mut local = HashMap::new();
    for chunk in chunks(&mut source)? {
        let (offset, size, hash) = chunk?;
        local.entry((size, hash)).or_insert(offset);
    }

    let mut segments: Vec<Segment> = Vec::new();
    let mut download_size = map_size;
    let mut ranges = 0;
    for (size, hash) in map.blocks {
        let local_offset = local.get(&(size, hash)).copied();
        if local_offset.is_none() {
            download_size += size;
        }
        if let Some(last) = segments.last_mut()
            && last.local_offset.map(|offset| offset + last.size) == local_offset
        {
            last.size += size;
        } else {
            ranges += usize::from(local_offset.is_none());
            segments.push(Segment { local_offset, size });
        }
    }
    if download_size > target_size * 85 / 100 || ranges > MAX_RANGES {
        return Err("Differential update exceeds the download budget".into());
    }

    let deadline = Instant::now() + Duration::from_secs(600);
    let mut offset = 0;
    let mut percent = 0;
    for segment in segments {
        let end = offset + segment.size;
        if let Some(local) = segment.local_offset {
            source
                .seek(SeekFrom::Start(local))
                .map_err(|e| e.to_string())?;
            if io::copy(&mut (&mut source).take(segment.size), sink).map_err(|e| e.to_string())?
                != segment.size
            {
                return Err("Local update package changed during reconstruction".into());
            }
        } else {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or("Differential update timed out")?;
            fetch_range(offset..end, sink, remaining.as_secs().max(1))?;
        }
        offset = end;
        let next = (offset * 99 / target_size) as u8;
        if next != percent {
            progress(next);
            percent = next;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn data(size: usize) -> Vec<u8> {
        let mut state = 0xe9f9_a546_u32;
        (0..size)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect()
    }

    #[test]
    fn reconstructs_shifted_data_and_refuses_an_unusable_base() {
        let dir = tempfile::tempdir().unwrap();
        let target_path = dir.path().join("target");
        let map_path = dir.path().join("map");
        let base_path = dir.path().join("base");
        let base = data(4 * 1024 * 1024);
        let mut target = base[111..1_002_000].to_vec();
        target.extend_from_slice(&[0; 17_111]);
        target.extend_from_slice(&base[1_028_000..]);
        std::fs::write(&base_path, &base).unwrap();
        std::fs::write(&target_path, &target).unwrap();
        write_block_map(&target_path, &map_path).unwrap();
        let map = std::fs::read(&map_path).unwrap();
        let mut sink = tempfile::tempfile().unwrap();
        let mut downloaded = 0;
        reconstruct(
            File::open(&base_path).unwrap(),
            &map,
            target.len() as u64,
            &mut sink,
            &mut |_| {},
            |range, sink, _| {
                downloaded += range.end - range.start;
                sink.write_all(&target[range.start as usize..range.end as usize])
                    .map_err(|e| e.to_string())
            },
        )
        .unwrap();
        sink.rewind().unwrap();
        let mut result = Vec::new();
        sink.read_to_end(&mut result).unwrap();
        assert_eq!(result, target);
        assert!(downloaded > 0);
        assert!(downloaded + (map.len() as u64) < target.len() as u64 / 4);

        std::fs::write(&base_path, b"wrong package").unwrap();
        for candidate in [&map[..], br#"{"version":99,"blocks":[]}"#] {
            assert!(
                reconstruct(
                    File::open(&base_path).unwrap(),
                    candidate,
                    target.len() as u64,
                    &mut sink,
                    &mut |_| {},
                    |_, _, _| panic!("should fall back before requesting ranges"),
                )
                .is_err()
            );
        }
    }
}
