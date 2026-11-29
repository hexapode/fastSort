//! External disk-streaming sort for `100g` (10–100 GB) datasets under a bounded RAM budget
//! (`<= 10 GB`). Enabled via `--features std`; stays `#![forbid(unsafe_code)]`.
//!
//! Performs a classic 2-phase external k-way merge sort:
//! 1. **Run generation:** Streams elements from `input` into bounded RAM chunks (sized to
//!    `mem_budget_bytes`), sorts each run in-memory using `fast_sort`, and writes sorted run
//!    files into `temp_dir`.
//! 2. **K-way merge:** Streams all sorted run files in parallel via buffered readers and merges
//!    them into `output` using a binary min-heap, cleaning up temporary run files afterward.

use core::cmp::Ordering;
use core::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::format;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::string::String;
use std::vec::Vec;

static CALL_SEQ: AtomicU64 = AtomicU64::new(0);

/// Binary serialization codec for streaming elements to/from disk during external sorting.
pub trait ExternalCodec: Sized {
    /// Reads one element from `reader`, returning `Ok(None)` cleanly at EOF.
    fn read_elem<R: Read>(reader: &mut R) -> io::Result<Option<Self>>;
    /// Writes one element to `writer`.
    fn write_elem<W: Write>(&self, writer: &mut W) -> io::Result<()>;
    /// Approximate in-memory footprint in bytes (used to enforce `mem_budget_bytes`).
    fn approx_mem_bytes(&self) -> usize {
        core::mem::size_of::<Self>()
    }
}

impl ExternalCodec for i64 {
    #[inline]
    fn read_elem<R: Read>(reader: &mut R) -> io::Result<Option<Self>> {
        let mut buf = [0u8; 8];
        let mut read = 0usize;
        while read < 8 {
            let n = reader.read(&mut buf[read..])?;
            if n == 0 {
                return if read == 0 {
                    Ok(None)
                } else {
                    Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated i64"))
                };
            }
            read += n;
        }
        Ok(Some(i64::from_le_bytes(buf)))
    }

    #[inline]
    fn write_elem<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        writer.write_all(&self.to_le_bytes())
    }
}

impl ExternalCodec for f64 {
    #[inline]
    fn read_elem<R: Read>(reader: &mut R) -> io::Result<Option<Self>> {
        let mut buf = [0u8; 8];
        let mut read = 0usize;
        while read < 8 {
            let n = reader.read(&mut buf[read..])?;
            if n == 0 {
                return if read == 0 {
                    Ok(None)
                } else {
                    Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated f64"))
                };
            }
            read += n;
        }
        Ok(Some(f64::from_le_bytes(buf)))
    }

    #[inline]
    fn write_elem<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        writer.write_all(&self.to_le_bytes())
    }
}

impl ExternalCodec for String {
    fn read_elem<R: Read>(reader: &mut R) -> io::Result<Option<Self>> {
        let mut len_buf = [0u8; 4];
        let mut read = 0usize;
        while read < 4 {
            let n = reader.read(&mut len_buf[read..])?;
            if n == 0 {
                return if read == 0 {
                    Ok(None)
                } else {
                    Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated string len"))
                };
            }
            read += n;
        }
        let len = u32::from_le_bytes(len_buf) as usize;
        let mut bytes = Vec::with_capacity(len);
        bytes.resize(len, 0u8);
        reader.read_exact(&mut bytes)?;
        String::from_utf8(bytes).map(Some).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, e)
        })
    }

    fn write_elem<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        let len = u32::try_from(self.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "string exceeds u32::MAX"))?;
        writer.write_all(&len.to_le_bytes())?;
        writer.write_all(self.as_bytes())
    }

    fn approx_mem_bytes(&self) -> usize {
        core::mem::size_of::<String>() + self.len()
    }
}

/// External disk-streaming sort for `i64` streams under `mem_budget_bytes` RAM.
pub fn sort_external_int<R: Read, W: Write>(
    input: &mut R,
    output: &mut W,
    mem_budget_bytes: usize,
    temp_dir: &Path,
) -> io::Result<u64> {
    sort_external_by(input, output, mem_budget_bytes, temp_dir, &mut |a: &i64, b: &i64| a.cmp(b))
}

/// External disk-streaming sort for `f64` (`total_cmp`) streams under `mem_budget_bytes` RAM.
pub fn sort_external_float<R: Read, W: Write>(
    input: &mut R,
    output: &mut W,
    mem_budget_bytes: usize,
    temp_dir: &Path,
) -> io::Result<u64> {
    sort_external_by(
        input,
        output,
        mem_budget_bytes,
        temp_dir,
        &mut |a: &f64, b: &f64| a.total_cmp(b),
    )
}

/// External disk-streaming sort for `String` streams under `mem_budget_bytes` RAM.
pub fn sort_external_string<R: Read, W: Write>(
    input: &mut R,
    output: &mut W,
    mem_budget_bytes: usize,
    temp_dir: &Path,
) -> io::Result<u64> {
    sort_external_by(
        input,
        output,
        mem_budget_bytes,
        temp_dir,
        &mut |a: &String, b: &String| a.cmp(b),
    )
}

/// Generic external disk-streaming k-way merge sort strictly bounded by `mem_budget_bytes`.
/// Returns the total number of elements sorted.
pub fn sort_external_by<T, R, W, F>(
    input: &mut R,
    output: &mut W,
    mem_budget_bytes: usize,
    temp_dir: &Path,
    compare: &mut F,
) -> io::Result<u64>
where
    T: ExternalCodec,
    R: Read,
    W: Write,
    F: FnMut(&T, &T) -> Ordering,
{
    let budget = mem_budget_bytes.max(4096);
    let mut reader = BufReader::with_capacity(64 * 1024, input);
    let mut writer = BufWriter::with_capacity(64 * 1024, output);

    // Phase 1: Generate sorted temporary runs bounded by `budget`.
    let mut run_paths: Vec<PathBuf> = Vec::new();
    let mut chunk: Vec<T> = Vec::new();
    let mut chunk_bytes = 0usize;
    let mut total_elems = 0u64;
    let mut scratch = [0u8; 1024];

    let pid = std::process::id();
    let call_id = CALL_SEQ.fetch_add(1, AtomicOrdering::Relaxed);

    while let Some(elem) = T::read_elem(&mut reader)? {
        chunk_bytes += elem.approx_mem_bytes();
        chunk.push(elem);
        total_elems += 1;

        if chunk_bytes >= budget {
            crate::sort_by(&mut chunk, &mut scratch, compare);
            let run_path =
                temp_dir.join(format!("fastsort_run_{}_{}_{}.tmp", pid, call_id, run_paths.len()));
            write_run(&run_path, &chunk)?;
            run_paths.push(run_path);
            chunk.clear();
            chunk_bytes = 0;
        }
    }

    // Fast path: entire input fit inside a single RAM chunk (0 temp files!).
    if run_paths.is_empty() {
        crate::sort_by(&mut chunk, &mut scratch, compare);
        for elem in &chunk {
            elem.write_elem(&mut writer)?;
        }
        writer.flush()?;
        return Ok(total_elems);
    }

    if !chunk.is_empty() {
        crate::sort_by(&mut chunk, &mut scratch, compare);
        let run_path =
            temp_dir.join(format!("fastsort_run_{}_{}_{}.tmp", pid, call_id, run_paths.len()));
        write_run(&run_path, &chunk)?;
        run_paths.push(run_path);
        chunk.clear();
    }

    // Phase 2: K-way merge using a manual binary min-heap (no `BinaryHeap` dependency).
    let merge_res = kway_merge(&run_paths, &mut writer, compare);
    for p in &run_paths {
        let _ = fs::remove_file(p);
    }
    merge_res?;
    writer.flush()?;
    Ok(total_elems)
}

fn write_run<T: ExternalCodec>(path: &Path, data: &[T]) -> io::Result<()> {
    let f = File::create(path)?;
    let mut w = BufWriter::with_capacity(64 * 1024, f);
    for elem in data {
        elem.write_elem(&mut w)?;
    }
    w.flush()
}

fn kway_merge<T, W, F>(run_paths: &[PathBuf], writer: &mut W, compare: &mut F) -> io::Result<()>
where
    T: ExternalCodec,
    W: Write,
    F: FnMut(&T, &T) -> Ordering,
{
    let mut readers: Vec<BufReader<File>> = Vec::with_capacity(run_paths.len());
    let mut heap: Vec<(T, usize)> = Vec::with_capacity(run_paths.len());

    for (idx, path) in run_paths.iter().enumerate() {
        let mut r = BufReader::with_capacity(32 * 1024, File::open(path)?);
        if let Some(first) = T::read_elem(&mut r)? {
            heap_push(&mut heap, (first, idx), compare);
        }
        readers.push(r);
    }

    while let Some((min_elem, src_idx)) = heap_pop(&mut heap, compare) {
        min_elem.write_elem(writer)?;
        if let Some(next_elem) = T::read_elem(&mut readers[src_idx])? {
            heap_push(&mut heap, (next_elem, src_idx), compare);
        }
    }

    Ok(())
}

fn heap_push<T, F>(heap: &mut Vec<(T, usize)>, item: (T, usize), compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    heap.push(item);
    let mut i = heap.len() - 1;
    while i > 0 {
        let parent = (i - 1) / 2;
        if compare(&heap[i].0, &heap[parent].0) == Ordering::Less {
            heap.swap(i, parent);
            i = parent;
        } else {
            break;
        }
    }
}

fn heap_pop<T, F>(heap: &mut Vec<(T, usize)>, compare: &mut F) -> Option<(T, usize)>
where
    F: FnMut(&T, &T) -> Ordering,
{
    if heap.is_empty() {
        return None;
    }
    let last = heap.len() - 1;
    heap.swap(0, last);
    let popped = heap.pop();
    let len = heap.len();
    let mut i = 0usize;
    loop {
        let left = 2 * i + 1;
        if left >= len {
            break;
        }
        let right = left + 1;
        let mut smallest = left;
        if right < len && compare(&heap[right].0, &heap[left].0) == Ordering::Less {
            smallest = right;
        }
        if compare(&heap[smallest].0, &heap[i].0) == Ordering::Less {
            heap.swap(i, smallest);
            i = smallest;
        } else {
            break;
        }
    }
    popped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_external_int_multichunk() {
        let input_vals: Vec<i64> = (0..5000i64).rev().map(|x| (x * 7919) % 10007 - 5000).collect();
        let mut raw_in = Vec::new();
        for v in &input_vals {
            v.write_elem(&mut raw_in).unwrap();
        }
        let mut cursor_in = Cursor::new(raw_in);
        let mut raw_out = Vec::new();
        let tmp = std::env::temp_dir();

        // Force ~10 runs with a tiny 4 KB RAM budget
        let count = sort_external_int(&mut cursor_in, &mut raw_out, 4096, &tmp).unwrap();
        assert_eq!(count, input_vals.len() as u64);

        let mut cursor_out = Cursor::new(raw_out);
        let mut got = Vec::new();
        while let Some(v) = i64::read_elem(&mut cursor_out).unwrap() {
            got.push(v);
        }
        let mut expected = input_vals;
        expected.sort_unstable();
        assert_eq!(got, expected);
    }

    #[test]
    fn test_external_string_multichunk() {
        let input_vals: Vec<String> = (0..600).rev().map(|i| format!("key_{:05}_payload", (i * 37) % 600)).collect();
        let mut raw_in = Vec::new();
        for s in &input_vals {
            s.write_elem(&mut raw_in).unwrap();
        }
        let mut cursor_in = Cursor::new(raw_in);
        let mut raw_out = Vec::new();
        let tmp = std::env::temp_dir();

        let count = sort_external_string(&mut cursor_in, &mut raw_out, 4096, &tmp).unwrap();
        assert_eq!(count, input_vals.len() as u64);

        let mut cursor_out = Cursor::new(raw_out);
        let mut got = Vec::new();
        while let Some(s) = String::read_elem(&mut cursor_out).unwrap() {
            got.push(s);
        }
        let mut expected = input_vals;
        expected.sort_unstable();
        assert_eq!(got, expected);
    }
}
