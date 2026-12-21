//! What it costs the producer to make a frame with the images kept and drawn into again, and with a
//! new image for every frame (the way the ring is switched off, to compare). Not a test of a
//! behaviour, so it is ignored: `cargo test -p eleganceui-wgpu --test frame_time -- --ignored
//! --nocapture`, on the adapter to measure (`ELG_GPU_SOFTWARE=1` for the software one).

#![cfg(target_os = "linux")]

mod common;

use common::{NORMAL, bridge, config, start, wait_for};
use eleganceui_wgpu::Error;
use std::time::{Duration, Instant};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const WARM_UP: usize = 30;
const FRAMES: usize = 300;

/// How long each of `FRAMES` calls took, with the first `WARM_UP` left out.
fn times(recycle: bool) -> Option<Vec<Duration>> {
    let (context, _reset) = start(NORMAL)?;
    let (mut bridge, _image) = bridge(&context, config(WIDTH, HEIGHT, wgpu_format(), 3));
    let mut times = Vec::new();
    let mut made = 0;

    bridge.set_recycling(recycle);

    while made < WARM_UP + FRAMES {
        let started = Instant::now();

        match bridge.clear_color(eleganceui_wgpu::wgpu::Color::GREEN) {
            Ok(()) => {
                if made >= WARM_UP {
                    times.push(started.elapsed());
                }

                made += 1;
            }
            Err(Error::Busy) => std::thread::sleep(Duration::from_micros(200)),
            Err(error) => panic!("{error}"),
        }
    }

    bridge.clear();
    wait_for("every frame to be given back", || bridge.in_flight() == 0);

    Some(times)
}

fn wgpu_format() -> eleganceui_wgpu::wgpu::TextureFormat {
    eleganceui_wgpu::wgpu::TextureFormat::Bgra8Unorm
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();

    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let mean = times.iter().map(|d| ms(*d)).sum::<f64>() / times.len() as f64;

    println!(
        "{name:>22}: mean {mean:6.3} ms   p50 {:6.3} ms   p95 {:6.3} ms   max {:6.3} ms",
        ms(times[times.len() / 2]),
        ms(times[times.len() * 95 / 100]),
        ms(*times.last().unwrap()),
    );
}

#[test]
#[ignore = "a measurement"]
fn the_time_to_make_a_frame_with_the_images_kept_and_with_new_ones() {
    // Alternated, so that what the machine does meanwhile is in both.
    for round in 0..2 {
        println!("round {round}");

        let Some(kept) = times(true) else {
            return;
        };
        let new = times(false).expect("an adapter");

        report("images kept (ring)", kept);
        report("a new image each", new);
    }
}
