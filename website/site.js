// Points the download buttons at the newest files. Without this script, or if
// GitHub doesn't answer, they simply open the releases page.
const REPO = "{{REPO}}";
const kinds = { windows: /-setup\.exe$/i, appimage: /\.AppImage$/, deb: /\.deb$/, rpm: /\.rpm$/, apk: /\.apk$/ };

const agent = navigator.userAgent;
const mine = /Android/i.test(agent) ? "apk" : /Windows/i.test(agent) ? "windows" : /Linux/i.test(agent) ? "appimage" : null;
if (mine) document.querySelector(`.button[data-asset=${mine}]`)?.classList.add("mine");

try {
  const response = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers: { accept: "application/vnd.github+json" } });
  if (response.ok) {
    const release = await response.json();
    for (const [kind, pattern] of Object.entries(kinds)) {
      const asset = release.assets?.find((a) => pattern.test(a.name) && a.browser_download_url.startsWith(`https://github.com/${REPO}/`));
      for (const link of document.querySelectorAll(`[data-asset=${kind}]`)) {
        const small = link.querySelector("small");
        if (asset) {
          link.href = asset.browser_download_url;
          if (small) small.textContent += `, ${Math.max(1, Math.round(asset.size / 1e6))} MB`;
        } else if (small) small.textContent = "See releases";
      }
    }
    document.getElementById("release").prepend(`Version ${release.tag_name.replace(/^v/, "")}. `);
  }
} catch { /* the plain links still work */ }
