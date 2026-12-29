// Makes a photo and a video inside the app under test, so that the tests need
// no files from elsewhere.
import { readFileSync, writeFileSync } from "node:fs";
import { ALL_FORMATS, BufferSource, BufferTarget, EncodedAudioPacketSource, EncodedPacket, EncodedVideoPacketSource, Input, Mp4OutputFormat, Output, WebMOutputFormat } from "mediabunny";

const scene = `(pen, w, h, t) => {
  const sky = pen.createLinearGradient(0, 0, 0, h);
  sky.addColorStop(0, "#1b2a6b"); sky.addColorStop(.55, "#e8637a"); sky.addColorStop(1, "#ffc46b");
  pen.fillStyle = sky; pen.fillRect(0, 0, w, h);
  pen.fillStyle = "#fff3cf"; pen.beginPath(); pen.arc(w * (.3 + t * .4), h * .42, Math.min(w, h) * .11, 0, 7); pen.fill();
  ["#6b2f6b", "#43204f", "#1d1030"].forEach((c, i) => {
    pen.fillStyle = c; pen.beginPath(); pen.moveTo(0, h);
    for (let n = 0, x = 0; n <= 60; n++, x = w * n / 60) pen.lineTo(x, h * (.62 + i * .11) + Math.sin(x / w * (7 + i * 3) + i * 2 + t * 2) * h * .045);
    pen.lineTo(w, h); pen.fill();
  });
}`;

const save = (file, text) => { writeFileSync(file, Buffer.from(text.slice(text.indexOf(",") + 1), "base64")); return file; };

export async function photo(app, file, width = 1600, height = 1200, turn = 0) {
  return save(file, await app.eval(`const c = document.createElement("canvas"); c.width = ${width}; c.height = ${height};
    const pen = c.getContext("2d"); (${scene})(pen, c.width, c.height, ${turn}); return c.toDataURL("image/png");`));
}

/** A ball on a table, something to cut out. Without the table it's a ready sticker. */
export async function ball(app, file, table = true) {
  return save(file, await app.eval(`const c = document.createElement("canvas"); c.width = 900; c.height = 700; const pen = c.getContext("2d");
    if (${table}) { const back = pen.createLinearGradient(0, 0, 0, 700); back.addColorStop(0, "#53685c"); back.addColorStop(.6, "#3c4c44"); back.addColorStop(.61, "#8a6f55"); back.addColorStop(1, "#5d4836"); pen.fillStyle = back; pen.fillRect(0, 0, 900, 700); }
    const light = pen.createRadialGradient(400, 280, 20, 450, 350, 190); light.addColorStop(0, "#ffd9a0"); light.addColorStop(.4, "#ff7a30"); light.addColorStop(1, "#b32810");
    pen.fillStyle = light; pen.beginPath(); pen.arc(450, 350, 180, 0, 7); pen.fill(); return c.toDataURL("image/png");`));
}

/** A video with sound. WebM has to be converted by the app; MP4 can stay as it
 * is, and says where it was recorded, like a phone's does. */
export async function video(app, file, { seconds = 2, width = 1080, height = 1920, mp4 = false, fps = 30 } = {}) {
  const made = await app.eval(`const parts = { video: [], audio: [], about: {} };
    const keep = (kind) => (chunk, meta) => {
      const data = new Uint8Array(chunk.byteLength); chunk.copyTo(data);
      let text = ""; for (let i = 0; i < data.length; i += 8192) text += String.fromCharCode(...data.subarray(i, i + 8192));
      parts[kind].push([btoa(text), chunk.type, chunk.timestamp / 1e6, (chunk.duration ?? 0) / 1e6]);
      if (meta?.decoderConfig) { const { description, ...rest } = meta.decoderConfig;
        const bytes = description && [...new Uint8Array(ArrayBuffer.isView(description) ? description.buffer.slice(description.byteOffset, description.byteOffset + description.byteLength) : description)];
        parts.about[kind] = { ...rest, description: bytes, colorSpace: undefined }; }
    };
    const c = new OffscreenCanvas(${width}, ${height}); const pen = c.getContext("2d");
    const film = new VideoEncoder({ output: keep("video"), error: (e) => { throw e; } });
    film.configure({ codec: ${mp4 ? '"avc1.4d0028", avc: { format: "avc" }' : '"vp8"'}, width: ${width}, height: ${height}, bitrate: 2e6, framerate: ${fps} });
    for (let i = 0; i < ${seconds * fps}; i++) {
      (${scene})(pen, c.width, c.height, i / ${seconds * fps});
      const frame = new VideoFrame(c, { timestamp: i / ${fps} * 1e6, duration: 1e6 / ${fps} }); film.encode(frame, { keyFrame: i % 30 === 0 }); frame.close();
      if (film.encodeQueueSize > 4) await new Promise((r) => film.addEventListener("dequeue", r, { once: true }));
    }
    await film.flush();
    const tone = new AudioEncoder({ output: keep("audio"), error: (e) => { throw e; } });
    tone.configure({ codec: "opus", sampleRate: 48000, numberOfChannels: 1, bitrate: 64000 });
    for (let i = 0; i < ${seconds * 10}; i++) {
      const data = Float32Array.from({ length: 4800 }, (_, n) => Math.sin((i * 4800 + n) / 48000 * 440 * 6.283) * .2);
      const sound = new AudioData({ format: "f32", sampleRate: 48000, numberOfFrames: 4800, numberOfChannels: 1, timestamp: i * 1e5, data }); tone.encode(sound); sound.close();
    }
    await tone.flush(); return parts;`);
  const output = new Output({ format: mp4 ? new Mp4OutputFormat({ fastStart: false }) : new WebMOutputFormat(), target: new BufferTarget() });
  const tracks = { video: new EncodedVideoPacketSource(mp4 ? "avc" : "vp8"), audio: new EncodedAudioPacketSource("opus") };
  output.addVideoTrack(tracks.video);
  output.addAudioTrack(tracks.audio);
  await output.start();
  for (const kind of ["video", "audio"]) {
    const about = made.about[kind];
    const decoderConfig = { ...about, description: about.description && Uint8Array.from(about.description) };
    for (const [data, type, at, lasts] of made[kind]) await tracks[kind].add(new EncodedPacket(Buffer.from(data, "base64"), type, at, lasts), { decoderConfig });
  }
  await output.finalize();
  let data = Buffer.from(output.target.buffer);
  if (mp4) {
    const place = Buffer.from("\0\0\0\x26udta\0\0\0\x1e\xa9xyz\0\x12\x15\xc7+52.3702+004.8952/", "latin1");
    data = withInside(data, "moov", place);
  }
  writeFileSync(file, data);
  return file;
}

/** Puts something at the end of one of an MP4's outer parts. That part has to
 * come last, because everything after it would move. */
function withInside(mp4, name, extra) {
  const parts = [];
  for (let at = 0; at < mp4.length; at += mp4.readUInt32BE(at)) parts.push(mp4.subarray(at, at + mp4.readUInt32BE(at)));
  const i = parts.findIndex((p) => p.toString("latin1", 4, 8) === name);
  const larger = Buffer.concat([parts[i], extra]);
  larger.writeUInt32BE(larger.length);
  if (i !== parts.length - 1) throw new Error(`${name} isn't the last part`);
  return Buffer.concat([...parts.slice(0, i), larger]);
}

/** What kind of video this is. */
export async function about(file) {
  const input = new Input({ source: new BufferSource(readFileSync(file)), formats: ALL_FORMATS });
  const track = await input.getPrimaryVideoTrack();
  const { averagePacketRate } = await track.computePacketStats();
  return { codec: await track.getCodec(), width: await track.getDisplayWidth(), height: await track.getDisplayHeight(), fps: Math.round(averagePacketRate), sound: !!(await input.getPrimaryAudioTrack()) };
}
