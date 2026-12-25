//! Benchmarks sequential vs hybrid parallel ZIP extraction under real Windows Defender.
//!
//! Run with: `cargo run --release -p hodoku-core --example bench_zip`

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hodoku_core::cancel::CancelToken;
use hodoku_core::pause::PauseToken;
use hodoku_core::unpack::zips;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn pseudo_data(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed;
    let mut buf = Vec::with_capacity(len);
    for i in 0..len {
        if i % 4 == 0 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        }
        // Mix compressible runs with entropy to approximate media/game files.
        buf.push(((state >> ((i % 4) * 8)) as u8) & 0x7F);
    }
    buf
}

fn create_large_zip(path: &Path) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for i in 0..6 {
        let data = pseudo_data(20 * 1024 * 1024, 0x1000 + i * 7919);
        writer
            .start_file(format!("track_{i:02}.bin"), opts)
            .unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap();
}

fn create_small_zip(path: &Path) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let data = pseudo_data(2048, 0x9999);
    for i in 0..5000 {
        writer
            .start_file(format!("dir_{:02}/item_{i:04}.txt", i % 50), opts)
            .unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap();
}

fn create_mixed_zip(path: &Path) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for i in 0..4 {
        let data = pseudo_data(20 * 1024 * 1024, 0x3333 + i * 3571);
        writer.start_file(format!("big_{i:02}.bin"), opts).unwrap();
        writer.write_all(&data).unwrap();
    }
    let small = pseudo_data(2048, 0x5555);
    for i in 0..2000 {
        writer
            .start_file(format!("small_{i:04}.txt"), opts)
            .unwrap();
        writer.write_all(&small).unwrap();
    }
    writer.finish().unwrap();
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn bench_case(label: &str, archive: &Path, work_root: &Path, runs: usize) {
    println!("\n=== {label} ===");
    let configs: &[(&str, Option<u64>)] = &[
        ("sequential", None),
        ("parallel >= 1 MiB", Some(1024 * 1024)),
        ("parallel >= 4 MiB", Some(4 * 1024 * 1024)),
        ("parallel >= 8 MiB", Some(8 * 1024 * 1024)),
    ];
    for &(name, threshold) in configs {
        let mut samples = Vec::with_capacity(runs);
        for run_idx in 0..runs {
            let dest = work_root.join(format!("out-{label}-{run_idx}"));
            let _ = fs::remove_dir_all(&dest);
            fs::create_dir_all(&dest).unwrap();
            let started = Instant::now();
            zips::benchmark_unpack(
                archive,
                &dest,
                threshold,
                &CancelToken::new(),
                &PauseToken::new(),
            )
            .unwrap();
            samples.push(started.elapsed());
            let _ = fs::remove_dir_all(&dest);
        }
        let med = median(samples.clone());
        let min = samples.iter().min().copied().unwrap();
        let max = samples.iter().max().copied().unwrap();
        println!(
            "  {name:<20} median {:>6.3} s  (min {:.3} s, max {:.3} s)",
            med.as_secs_f64(),
            min.as_secs_f64(),
            max.as_secs_f64()
        );
    }
}

fn main() {
    let root = PathBuf::from(r"D:\Dev\hodoku\bench");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let large_zip = root.join("large.zip");
    let small_zip = root.join("small.zip");
    let mixed_zip = root.join("mixed.zip");

    println!("Generating benchmark archives in {}...", root.display());
    create_large_zip(&large_zip);
    create_small_zip(&small_zip);
    create_mixed_zip(&mixed_zip);

    bench_case("large-6x20MB", &large_zip, &root, 3);
    bench_case("small-5000x2KB", &small_zip, &root, 3);
    bench_case("mixed-4x20MB-2000x2KB", &mixed_zip, &root, 3);

    let _ = fs::remove_dir_all(&root);
    println!("\nCleaned up {}", root.display());
}
