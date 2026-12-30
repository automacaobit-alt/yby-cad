// Runs before the page's own scripts, inside the Android app only (MainActivity.java serves it).
// A WebView has no downloads and no tabs, so files the app hands over go to Android's own
// "save as" window through `YbyAndroid`.
(() => {
  const android = window.YbyAndroid;
  if (!android) return;
  // The app's files are inside the APK: a second copy kept for offline use would only take room.
  delete Navigator.prototype.serviceWorker;
  // The app keeps the assistant's key in local storage, a plain file on a phone: Android keeps
  // it encrypted instead.
  const SECRET = "solidcraft.secret.";
  const { getItem, setItem, removeItem } = Storage.prototype;
  const secret = (store, key) => store === window.localStorage && String(key).startsWith(SECRET);
  Storage.prototype.getItem = function (key) {
    return secret(this, key) ? android.secret(String(key)) ?? null : getItem.call(this, key);
  };
  Storage.prototype.setItem = function (key, value) {
    if (!secret(this, key)) return setItem.call(this, key, value);
    if (!android.keepSecret(String(key), String(value))) throw new Error("the phone did not keep the key");
  };
  Storage.prototype.removeItem = function (key) {
    if (!secret(this, key)) return removeItem.call(this, key);
    if (!android.dropSecret(String(key))) throw new Error("the phone did not delete the key");
  };
  // A multiple of 3, so each piece's base64 stands on its own.
  const PIECE = 3 * 256 * 1024;
  const base64 = (blob) => new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result.slice(reader.result.indexOf(",") + 1));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
  const send = async (blob, name) => {
    if (!android.begin(name || "YBY CAD")) return false;
    for (let at = 0; at < blob.size; at += PIECE) {
      if (!android.piece(await base64(blob.slice(at, at + PIECE)))) return false;
    }
    return true;
  };
  // One file at a time: Android shows one window at a time.
  let last = Promise.resolve();
  const save = (url, name) => {
    // Read now: the app revokes the URL soon after.
    const file = fetch(url).then((r) => r.blob());
    last = last.then(async () => {
      if (await send(await file, name)) android.end();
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

  // --- Designs in the phone's folders ---------------------------------------------------------
  // A WebView has no showSaveFilePicker: these are the browser's calls over Android's windows,
  // so Save As asks for a folder, Save writes to that same file and Open reads it back.
  const asked = new Map();
  let count = 0;
  const ask = (start) => new Promise((resolve, reject) => {
    asked.set(++count, { resolve, reject });
    start(count);
  });
  window.YbyDone = (id, uri, name, error) => {
    const question = asked.get(id);
    asked.delete(id);
    if (!question) return;
    if (error !== null) question.reject(new Error(error));
    else if (uri === null) question.reject(new DOMException("closed", "AbortError"));
    else question.resolve({ uri, name });
  };
  if (window.FileSystemFileHandle && window.FileSystemWritableFileStream) {
    const kind = Object.create(FileSystemFileHandle.prototype);
    const calls = {
      async getFile() {
        const r = await fetch("/.arquivo?uri=" + encodeURIComponent(this.ybyUri));
        if (!r.ok) throw new DOMException("the file could not be found", "NotFoundError");
        return new File([await r.blob()], this.name);
      },
      async createWritable() {
        const parts = [];
        const { ybyUri, name } = this;
        const stream = Object.create(FileSystemWritableFileStream.prototype);
        const does = {
          async write(bytes) { parts.push(bytes); },
          async abort() { parts.length = 0; },
          close() {
            const stored = last.then(async () => {
              if (!await send(new Blob(parts), name)) throw new Error("the phone's storage refused the file");
              await ask((id) => android.store(id, ybyUri));
            });
            last = stored.catch(() => {});
            return stored;
          },
        };
        for (const [key, value] of Object.entries(does)) Object.defineProperty(stream, key, { value });
        return stream;
      },
      async isSameEntry(other) { return this.ybyUri === other.ybyUri; },
      async queryPermission() { return "granted"; },
      async requestPermission() { return "granted"; },
    };
    for (const [key, value] of Object.entries(calls)) Object.defineProperty(kind, key, { value });
    const handle = (uri, name) => Object.create(kind, {
      ybyUri: { value: uri, enumerable: true },
      name: { value: name, enumerable: true },
    });
    window.showSaveFilePicker = async (options) => {
      const { uri, name } = await ask((id) => android.pick(id, (options && options.suggestedName) || "YBY CAD.sc"));
      return handle(uri, name);
    };
    window.showOpenFilePicker = async () => {
      const { uri, name } = await ask((id) => android.pick(id, null));
      return [handle(uri, name)];
    };
    // IndexedDB keeps a handle's address and name only: make it a handle again when it is read.
    const result = Object.getOwnPropertyDescriptor(IDBRequest.prototype, "result");
    Object.defineProperty(IDBRequest.prototype, "result", {
      ...result,
      get() {
        const value = result.get.call(this);
        return value && typeof value.ybyUri === "string" ? handle(value.ybyUri, value.name) : value;
      },
    });
  }

  // --- The keyboard ---------------------------------------------------------------------------
  // The page writes through one hidden <input>, which also gets the focus when a tool's window
  // opens with a value ready to change. The keyboard comes up when the person taps the box being
  // written in, or when a wide box (a search, a name) opens; not over every tool.
  const WIDE = 220;
  let input = null, tap = null, opened = -1e9, left = -1e9, until = 0;
  const box = () => (input.dataset.field || "").split(" ").map(Number);
  const wanted = (now) => {
    const [x, y, w, h] = box();
    if (!(w > 0)) return false;
    if (now - opened < 1500 && w >= WIDE) return true;
    return tap !== null && now - tap.at < 1500 && tap.x > x - 10 && tap.x < x + w + 10 && tap.y > y - 10 && tap.y < y + h + 10;
  };
  const look = () => {
    const now = performance.now();
    if (input && document.activeElement === input && wanted(now)) {
      until = 0;
      tap = null;
      if (input.inputMode !== "text") {
        input.inputMode = "text";
        input.blur();
        input.focus({ preventScroll: true });
      }
      android.keyboard();
    }
    if (now < until) requestAnimationFrame(look);
    else until = 0;
  };
  const watch = () => {
    const idle = until === 0;
    until = performance.now() + 1500;
    if (idle) requestAnimationFrame(look);
  };
  let down = null;
  window.addEventListener("touchstart", (e) => {
    const t = e.touches[0];
    down = e.touches.length === 1 ? { x: t.clientX, y: t.clientY } : null;
  }, { capture: true, passive: true });
  window.addEventListener("touchend", (e) => {
    const t = e.changedTouches[0];
    if (down && t && Math.hypot(t.clientX - down.x, t.clientY - down.y) < 12) {
      tap = { x: t.clientX, y: t.clientY, at: performance.now() };
      watch();
    }
    down = null;
  }, { capture: true, passive: true });
  const adopt = (found) => {
    input = found;
    input.inputMode = "none";
    input.addEventListener("focus", () => {
      if (performance.now() - left > 250) opened = performance.now();
      watch();
    });
    input.addEventListener("blur", () => {
      left = performance.now();
      setTimeout(() => { if (document.activeElement !== input) input.inputMode = "none"; }, 300);
    });
  };
  new MutationObserver((changes, observer) => {
    const found = document.querySelector("canvas + input");
    if (found) {
      observer.disconnect();
      adopt(found);
    }
  }).observe(document, { childList: true, subtree: true });
})();
