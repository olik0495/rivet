// Getting photos and videos ready to upload: smaller, in a format every device
// plays, and without the place where they were taken.
import { fileAdd, fileDrop } from "./api";
import { h } from "./dom";

// See crates/types/src/upload.rs.
const MAX_PHOTO = 3_000_000;
const MAX_VIDEO = 60_000_000;
const MAX_SECONDS = 180;

export interface Picture { blob: Blob; width: number; height: number }
export interface Video { blob: Blob; cover: Picture | null }

const problem = (message: string) => ({ code: "invalid", message });

/** Opens the system's window for choosing files. */
export function choose(accept: string, multiple: boolean, then: (files: File[]) => void): void {
  document.querySelector(".picked-file")?.remove();
  const input = h("input", { type: "file", accept, multiple, class: "picked-file", hidden: true, "aria-label": "Choose a file", onchange: () => {
    const files = [...(input.files ?? [])];
    input.remove();
    if (files.length) then(files);
  } });
  document.body.append(input);
  input.click();
}

/** A photo as a canvas, at most `max` pixels long. */
export async function openPhoto(file: Blob, max = 2048): Promise<HTMLCanvasElement> {
  const photo = await createImageBitmap(file);
  const shrink = Math.min(1, max / Math.max(photo.width, photo.height));
  const canvas = h("canvas", { width: Math.max(1, Math.round(photo.width * shrink)), height: Math.max(1, Math.round(photo.height * shrink)) });
  const pen = canvas.getContext("2d")!;
  pen.imageSmoothingQuality = "high";
  pen.drawImage(photo, 0, 0, canvas.width, canvas.height);
  photo.close();
  return canvas;
}

/** A picture that's small enough. Drawing it again leaves out everything else.
 * WebP is a good deal smaller than JPEG, and every system Rivet runs on shows
 * it. JPEG XL and H.265 would be smaller still, but Windows' web view can't
 * show the first or make the second (tested in December 2026). */
export async function pack(canvas: HTMLCanvasElement): Promise<Picture> {
  // See-through parts turn white, as people expect in a photo.
  const flat = h("canvas", { width: canvas.width, height: canvas.height });
  const pen = flat.getContext("2d")!;
  pen.fillStyle = "#fff";
  pen.fillRect(0, 0, flat.width, flat.height);
  pen.drawImage(canvas, 0, 0);
  const make = (type: string, quality: number) => new Promise<Blob | null>((done) => flat.toBlob(done, type, quality));
  for (const quality of [.84, .75, .6, .4]) {
    // A system that can't make WebP gives a PNG instead.
    let blob = await make("image/webp", quality);
    if (blob?.type !== "image/webp") blob = await make("image/jpeg", quality);
    if (blob && blob.size <= MAX_PHOTO) return { blob, width: flat.width, height: flat.height };
  }
  throw problem("That photo couldn't be made small enough.");
}

export async function preparePhoto(file: File): Promise<Picture> {
  let canvas: HTMLCanvasElement;
  try { canvas = await openPhoto(file); }
  catch { throw problem("That file can't be opened as a picture. Try a JPG or PNG."); }
  return pack(canvas);
}

/** Mediabunny always asks for H.264's "High" profile, which some phones can't
 * make. They all make "Main", so they get asked for that instead. */
async function askForMain(width: number, height: number): Promise<void> {
  const can = async (codec: string) => !!(await VideoEncoder.isConfigSupported({ codec, width, height, bitrate: 2_500_000, framerate: 30 }).catch(() => null))?.supported;
  if (await can("avc1.640028") || !(await can("avc1.4d0028"))) return;
  const main = (config: VideoEncoderConfig) => ({ ...config, codec: config.codec.replace(/^avc1\.64../, "avc1.4d00") });
  globalThis.VideoEncoder = class extends VideoEncoder {
    static override isConfigSupported(config: VideoEncoderConfig) { return super.isConfigSupported(main(config)); }
    override configure(config: VideoEncoderConfig) { super.configure(main(config)); }
  };
}

/** Converts a video, unless it's fine already. Gives null when this device can't. */
async function convert(file: File, hear: (part: number) => void, stop: AbortSignal, longest: number): Promise<Blob | null> {
  const { ALL_FORMATS, BlobSource, BufferTarget, Conversion, Input, Mp4OutputFormat, Output, Quality, canEncodeAudio } = await import("mediabunny");
  const input = new Input({ source: new BlobSource(file), formats: ALL_FORMATS });
  try {
    const track = await input.getPrimaryVideoTrack().catch(() => { throw problem("That file isn't a video Rivet can read."); });
    if (!track) throw problem("There's no picture in that video.");
    const seconds = await input.computeDuration();
    if (seconds > longest + 1) throw problem(`This can be up to ${longest / 60} ${longest > 60 ? "minutes" : "minute"} long. Trim the video first, then add it again.`);
    if (typeof VideoEncoder === "undefined") return null;
    const [width, height] = [await track.getDisplayWidth(), await track.getDisplayHeight()];
    const shrink = Math.min(1, 720 / Math.min(width, height), 1600 / Math.max(width, height));
    const { averagePacketRate: rate } = await track.computePacketStats(120);
    const bitrate = Math.min(2_500_000, Math.floor((MAX_VIDEO * .85 * 8) / Math.max(1, seconds)) - 128_000);
    const fine = (await track.getCodec()) === "avc" && shrink === 1 && rate < 31 && (file.size * 8) / Math.max(1, seconds) < bitrate * 1.4;
    const even = (n: number) => Math.max(2, Math.round((n * shrink) / 2) * 2);
    if (!fine) await askForMain(even(width), even(height));
    const output = new Output({ format: new Mp4OutputFormat({ fastStart: "in-memory" }), target: new BufferTarget() });
    const conversion = await Conversion.init({
      input, output, tracks: "primary", tags: {}, showWarnings: false,
      video: fine ? { codec: "avc" } : { codec: "avc", width: even(width), height: even(height), fit: "contain", quality: new Quality({ bitrate }), ...(rate >= 31 ? { frameRate: 30 } : {}) },
      audio: { codec: await canEncodeAudio("aac") ? "aac" : "opus", quality: new Quality({ bitrate: 128_000 }) },
    });
    if (!conversion.isValid || !conversion.utilizedTracks.some((t) => t.type === "video")) return null;
    conversion.onProgress = hear;
    const cancel = () => void conversion.cancel();
    stop.addEventListener("abort", cancel);
    try { await conversion.execute(); }
    finally { stop.removeEventListener("abort", cancel); }
    const data = (output.target as InstanceType<typeof BufferTarget>).buffer;
    return data ? new Blob([data], { type: "video/mp4" }) : null;
  } finally { input.dispose(); }
}

/** Plays the beginning, to see that it works, and takes a still picture. */
async function firstFrame(blob: Blob): Promise<Picture> {
  const url = URL.createObjectURL(blob);
  const video = h("video", { muted: true, playsInline: true, preload: "auto" });
  const event = (name: string) => new Promise<void>((done, fail) => {
    const late = setTimeout(() => fail(new Error(`no ${name}`)), 10_000);
    video.addEventListener(name, () => { clearTimeout(late); done(); }, { once: true });
    video.addEventListener("error", () => { clearTimeout(late); fail(new Error("unplayable")); }, { once: true });
  });
  try {
    const ready = event("loadeddata");
    video.src = url;
    await ready;
    // The very first picture is often black.
    const moved = event("seeked");
    video.currentTime = Math.min(.5, (video.duration || 1) / 3);
    await moved;
    const shrink = Math.min(1, 960 / Math.max(video.videoWidth, video.videoHeight));
    const canvas = h("canvas", { width: Math.max(1, Math.round(video.videoWidth * shrink)), height: Math.max(1, Math.round(video.videoHeight * shrink)) });
    canvas.getContext("2d")!.drawImage(video, 0, 0, canvas.width, canvas.height);
    return await pack(canvas);
  } finally {
    video.removeAttribute("src");
    video.load();
    URL.revokeObjectURL(url);
  }
}

export async function prepareVideo(file: File, hear: (part: number) => void, stop: AbortSignal, longest = MAX_SECONDS): Promise<Video> {
  let blob: Blob | null = null;
  try { blob = await convert(file, hear, stop, longest); }
  catch (e) {
    if (stop.aborted || (e && typeof e === "object" && "code" in e)) throw e;
    console.warn("This video couldn't be converted", e);
  }
  if (stop.aborted) throw problem("Stopped.");
  // As it is, then, if that can work. The app takes out where it was recorded.
  if (!blob && !/^video\/(mp4|webm)$/.test(file.type)) throw problem("This device can't convert that video. Use an MP4 or WebM file.");
  blob ??= file;
  if (blob.size > MAX_VIDEO) throw problem("That video is too large. It can be up to 60 MB.");
  let cover: Picture | null = null;
  try { cover = await firstFrame(blob); }
  catch (e) {
    if (e instanceof Error && e.message === "unplayable") throw problem("This device can't play that video, so it can't be posted.");
  }
  return { blob, cover };
}

let last = 0;

/** Hands a file to the app in pieces, and gives the number it goes by. */
export async function hand(blob: Blob): Promise<number> {
  const id = ++last;
  const size = 1_500_000;
  try {
    for (let at = 0; at < blob.size; at += size) {
      const piece = blob.slice(at, at + size);
      const text = await new Promise<string>((done, fail) => {
        const reader = new FileReader();
        reader.onload = () => done(String(reader.result));
        reader.onerror = () => fail(problem("That file couldn't be read."));
        reader.readAsDataURL(piece);
      });
      await fileAdd(id, text.slice(text.indexOf(",") + 1));
    }
  } catch (e) { void fileDrop([id]); throw e; }
  return id;
}
