# rivet-cutout

Finds the subject of a picture, for stickers. It runs on the device.

`u2netp.onnx` is the small [U²-Net](https://github.com/xuebinqin/U-2-Net) by Xuebin Qin, Zichen Zhang, Chenyang Huang, Masood Dehghan, Osmar R. Zaiane and Martin Jagersand, under the Apache License 2.0 (`LICENSE-APACHE`). The file is the one [rembg](https://github.com/danielgatis/rembg) publishes, unchanged (MD5 `8e83ca70e441ab06c318d82300c84806`).

Try it on a PNG of at most 1024 pixels: `cargo run --release -p rivet-cutout --example try -- photo.png out.png`
