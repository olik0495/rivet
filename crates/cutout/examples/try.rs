//! Cuts a PNG out and says how long it took:
//! `cargo run --release -p rivet-cutout --example try -- photo.png out.png`
#![allow(clippy::unwrap_used)]
use std::{env, fs::File, io::BufReader, time::Instant};

fn main() {
    let names: Vec<String> = env::args().skip(1).collect();
    for pair in names.as_chunks::<2>().0 {
        let mut reader = png::Decoder::new(BufReader::new(File::open(&pair[0]).unwrap())).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        let (w, h) = (info.width as usize, info.height as usize);
        let step = info.color_type.samples();
        let rgb: Vec<u8> = data.chunks_exact(step).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let start = Instant::now();
        let mask = rivet_cutout::subject(&rgb, w, h).unwrap();
        println!("{} {w}x{h}: {:?}, found: {}", pair[0], start.elapsed(), mask.is_some());
        let Some(mask) = mask else { continue };
        let mut out = png::Encoder::new(File::create(&pair[1]).unwrap(), info.width, info.height);
        out.set_color(png::ColorType::Rgb);
        let flat: Vec<u8> = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&mask)
            .flat_map(|(p, a)| {
                let a = u32::from(*a);
                [(p[0], 40), (p[1], 200), (p[2], 90)]
                    .map(|(v, back)| ((u32::from(v) * a + back * (255 - a)) / 255) as u8)
            })
            .collect();
        out.write_header().unwrap().write_image_data(&flat).unwrap();
    }
}
