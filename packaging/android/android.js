// Runs before the page's own scripts, inside the Android app only (MainActivity.java serves it).
// A WebView has no downloads and no tabs, so files the app hands over go to Android's own
// "save as" window through `YbyAndroid`.
(() => {
  const android = window.YbyAndroid;
  if (!android) return;
  // The app's files are inside the APK: a second copy kept for offline use would only take room.
  delete Navigator.prototype.serviceWorker;
  // A multiple of 3, so each piece's base64 stands on its own.
  const PIECE = 3 * 256 * 1024;
  const base64 = (blob) => new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result.slice(reader.result.indexOf(",") + 1));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
  // One file at a time: Android shows one window at a time.
  let last = Promise.resolve();
  const save = (url, name) => {
    // Read now: the app revokes the URL soon after.
    const file = fetch(url).then((r) => r.blob());
    last = last.then(async () => {
      const blob = await file;
      if (!android.begin(name || "YBY CAD")) return;
      for (let at = 0; at < blob.size; at += PIECE) {
        if (!android.piece(await base64(blob.slice(at, at + PIECE)))) return;
      }
      android.end();
    }).catch((e) => android.failed(String(e && e.message ? e.message : e)));
  };
  const click = HTMLAnchorElement.prototype.click;
  HTMLAnchorElement.prototype.click = function () {
    if (this.hasAttribute("download") && this.href.startsWith("blob:")) save(this.href, this.download);
    else click.call(this);
  };
  window.open = (url) => {
    const target = String(url || "");
    if (target.startsWith("blob:")) save(target, "YBY CAD.pdf");
    else if (target.startsWith("https://")) android.browse(target);
    else return null;
    return window;
  };
})();
