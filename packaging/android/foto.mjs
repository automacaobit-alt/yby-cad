// Has the app in the emulator take a realistic photo, over the page's own `window.solidcraft`.
//   node --experimental-websocket foto.mjs <local port of the WebView's debugging socket> <shown> <adb> <pictures folder>
// Prints how long it took; fails when the photo does. `shown` runs once the photo's window is open.
import { execSync } from "node:child_process";

const [port, shown, adb, out] = process.argv.slice(2);
const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = pages.find((p) => p.type === "page");
const socket = new WebSocket(page.webSocketDebuggerUrl.replace(/\/\/[^/]*/, `//127.0.0.1:${port}`));
await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = () => reject(new Error("no connection to the page")); });
const waiting = new Map();
socket.onmessage = ({ data }) => {
  const answer = JSON.parse(data);
  waiting.get(answer.id)?.(answer);
  waiting.delete(answer.id);
};
let asked = 0;
const run = async (code) => {
  const id = ++asked;
  const answer = await new Promise((resolve) => {
    waiting.set(id, resolve);
    socket.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression: code, awaitPromise: true, returnByValue: true } }));
  });
  const { result, exceptionDetails } = answer.result ?? {};
  if (!result || exceptionDetails) throw new Error(JSON.stringify(exceptionDetails ?? answer).slice(0, 900));
  return result.value;
};
const execute = (command, params) => run(`window.solidcraft.execute(${JSON.stringify(command)}, ${JSON.stringify(params)})`);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

await run(`window.solidcraft.request("ui.home", {open: false})`);
// The assistant's key: kept, read back, not in the page's own plain storage, deleted.
const key = "solidcraft.secret.teste";
const kept = await run(`(() => {
  localStorage.setItem("${key}", "um segredo");
  const read = localStorage.getItem("${key}");
  const plain = Object.keys(localStorage).includes("${key}");
  localStorage.removeItem("${key}");
  return JSON.stringify([read, plain, localStorage.getItem("${key}")]);
})()`);
if (kept !== '["um segredo",false,null]') throw new Error(`the phone keeps secrets wrong: ${kept}`);
console.log("secret kept and deleted");
// The assistant's panel, and the window that asks for the key: typed in Android, read by the page.
const phone = (line) => execSync(`"${adb}" ${line}`, { encoding: "utf8" });
const picture = (name) => phone(`exec-out screencap -p > "${out}/${name}.png"`);
await run(`window.solidcraft.request("ui.start", {command: "ui.assistant"})`);
await sleep(3000);
picture("ia");
await run(`void setTimeout(() => { window.typed = prompt("Teste da chave"); }, 50)`);
await sleep(3000);
picture("ia-chave");
phone("shell input text segredo");
await sleep(2000);
phone("shell uiautomator dump /sdcard/janela.xml");
const button = phone("shell cat /sdcard/janela.xml").match(/text="OK"[^>]*bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/i);
if (!button) throw new Error("the window for the key has no OK button");
const [left, top, right, bottom] = button.slice(1).map(Number);
phone(`shell input tap ${(left + right) >> 1} ${(top + bottom) >> 1}`);
await sleep(2000);
const typed = await run("window.typed");
if (typed !== "segredo") throw new Error(`the page read another key: ${typed}`);
console.log("key typed in Android's window");
await run(`window.solidcraft.request("ui.start", {command: "ui.assistant"})`);
await execute("solid.box", { length: 15, width: 550, height: 720, body_name: "Lado", operation: "new" });
await execute("solid.box", { length: 400, width: 15, height: 720, corner: [15, -15, 0], body_name: "Porta", operation: "new" });
await run(`window.solidcraft.request("ui.start", {command: "appearance.photo"})`);
await sleep(3000);
if (shown) execSync(shown, { stdio: "inherit" });
const started = Date.now();
const ready = await execute("appearance.photo", { finish: "oak" });
// The emulator draws the page by software and leaves the photo little time: a small one will do.
const [width, height] = [160, 120];
await execute("render.settings.set", { name: ready.setup, set: { width, height } });
const { job } = await execute("render.start", { setup: ready.setup });
console.log(`photo of ${width} x ${height}, for ${ready.width} x ${ready.height}`);
for (let last = -1; ; await sleep(2000)) {
  const status = await execute("render.status", { job });
  if (status.error) throw new Error(JSON.stringify(status.error));
  const { phase, done, total } = status.progress;
  const share = Math.floor((10 * done) / Math.max(total, 1));
  const seconds = Math.round((Date.now() - started) / 1000);
  if (share !== last) console.log(`${seconds} s: ${phase}, ${share * 10}%`);
  last = share;
  if (phase === "completed") break;
  if (phase === "failed" || phase === "cancelled") throw new Error(`the photo ended as ${phase}`);
  if (seconds > 720) throw new Error("the photo took more than 12 minutes");
}
console.log("photo taken");
socket.close();
