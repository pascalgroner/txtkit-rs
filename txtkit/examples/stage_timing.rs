//! Stage timings for opening a file: `cargo run --release --example stage_timing -- <file>`.
use std::time::Instant;

use txtkit::core::{encoding, eol};

fn main() {
    let path = std::env::args().nth(1).expect("usage: stage_timing <file>");
    let t = Instant::now();
    let bytes = std::fs::read(&path).unwrap();
    println!("read    {:>6.0} ms", t.elapsed().as_secs_f64() * 1e3);

    let t = Instant::now();
    let det = encoding::detect(&bytes, encoding_rs::UTF_8);
    println!("detect  {:>6.0} ms ({:?})", t.elapsed().as_secs_f64() * 1e3, det.origin);

    let t = Instant::now();
    let dec = encoding::decode(&bytes, &det);
    println!("decode  {:>6.0} ms", t.elapsed().as_secs_f64() * 1e3);

    let t = Instant::now();
    let scan = eol::scan_str(&dec.text);
    println!("scan    {:>6.0} ms ({:?})", t.elapsed().as_secs_f64() * 1e3, scan.dominant());

    let t = Instant::now();
    let rope = ropey::Rope::from_str(&dec.text);
    println!("rope    {:>6.0} ms ({} lines)", t.elapsed().as_secs_f64() * 1e3, rope.len_lines());

    let t = Instant::now();
    let out = encoding::encode(&rope.to_string(), det.encoding, det.bom).unwrap();
    println!("save    {:>6.0} ms ({} bytes)", t.elapsed().as_secs_f64() * 1e3, out.len());
}
