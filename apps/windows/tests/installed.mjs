// Clicks through the installed app on a real Windows, through WebView2's own debugging port, 9333.
// The workflow opens that port with a setting on the test PC. The app itself never does.
// node tests/installed.mjs <Kural.exe> <folder for pictures> [download]
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";

const [exe, pictures, download] = process.argv.slice(2);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
mkdirSync(pictures, { recursive: true });

function start() {
  const app = spawn(exe, { stdio: "inherit" });
  app.on("exit", (code) => console.log("Kural ended with", code));
  return app;
}

/** Waits until `find` gives something that is true. */
async function until(what, find, seconds = 20) {
  for (let i = 0; i < seconds * 4; i++) {
    const found = await find().catch(() => null);
    if (found) return found;
    await wait(250);
  }
  await picture("problem").catch(() => {});
  throw new Error(`Waited ${seconds} s for ${what}. On screen: ${await run("document.body.innerText").catch(() => "nothing")}`);
}

let socket;
let count = 0;
const waiting = new Map();
const problems = [];

async function connect(ends) {
  const page = await until(`the page ${ends ?? "of the main window"}`, async () => {
    const pages = await (await fetch("http://127.0.0.1:9333/json")).json();
    // A window that is still opening has no address yet, so it could be the pill.
    return pages.find((x) => x.type === "page" && x.url.startsWith("http") && (ends ? x.url.includes(ends) : !x.url.includes("pill")));
  }, 60);
  socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((done, fail) => ((socket.onopen = done), (socket.onerror = fail)));
  socket.onmessage = ({ data }) => {
    const { id, result, error, method, params } = JSON.parse(data);
    if (method === "Runtime.exceptionThrown") problems.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    if (method === "Log.entryAdded" && params.entry.level === "error") problems.push(params.entry.text);
    waiting.get(id)?.(error ? Promise.reject(new Error(error.message)) : result);
    waiting.delete(id);
  };
  await ask("Runtime.enable");
  await ask("Log.enable");
}

const ask = (method, params = {}) =>
  new Promise((done) => {
    waiting.set(++count, done);
    socket.send(JSON.stringify({ id: count, method, params }));
  });

async function run(code) {
  const { result, exceptionDetails } = await ask("Runtime.evaluate", { expression: code, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? String(exceptionDetails.exception?.value));
  return result.value;
}

async function picture(name) {
  await wait(500); // Until it stops moving.
  const { data } = await ask("Page.captureScreenshot", { format: "png" });
  writeFileSync(`${pictures}/${name}.png`, Buffer.from(data, "base64"));
}

const kural = (command, values = {}) => run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(values)})`);
const shows = (text) => until(`“${text}”`, () => run(`document.body.innerText.includes(${JSON.stringify(text)})`));
const click = async (text) => {
  await until(`the button “${text}”`, () => run(`(() => { const one = [...document.querySelectorAll("button")].find((x) => !x.disabled && (x.innerText.trim() === ${JSON.stringify(text)} || x.ariaLabel === ${JSON.stringify(text)})); one?.click(); return !!one; })()`));
};
const type = async (field, text) => {
  await until(`the field “${field}”`, () => run(`(() => { const one = document.querySelector('input[aria-label=${JSON.stringify(field)}]'); one?.focus(); one?.select(); return !!one; })()`));
  await ask("Input.insertText", { text });
};

let app = start();
await connect();
await shows("Welcome to Kural");
assert.equal((await kural("state")).shortcutTaken, false, "Windows or another program has the first shortcut");
console.log("This PC:", await kural("this_pc"), "microphones:", (await kural("microphones")).length);
await picture("1-welcome");
await type("Your name", "Arun");
await click("Continue");
await shows("The speech model");
if (download) {
  const began = Date.now();
  await click("Download");
  // GitHub's internet can finish all of it in a few seconds, so pause as soon as something is there.
  await until("the download to begin", async () => (await kural("download")).done > 0);
  await click("Pause");
  await shows("Continue Download");
  const kept = (await kural("download")).done;
  assert.ok(kept > 0);
  await picture("2-download");
  await click("Continue Download");
  await until("the speech model", async () => {
    const now = await kural("download");
    if (now.problem) throw new Error(now.problem);
    return now.state === "done";
  }, 900);
  console.log(`Downloaded and got ready in ${Math.round((Date.now() - began) / 1000)} s`);
  await until("the models to be used", async () => (await kural("state")).canTranscribe, 60);
  await click("Continue");
} else {
  await picture("2-download");
  await click("Continue Without It");
}
await shows("Try it");
await picture("3-try");
await click("Skip");
if (download) {
  await shows("Your voice");
  await click("Done");
}
await shows("No meetings yet");
await picture("4-meetings");

// GitHub's PCs have no sound, so this only shows that Kural says so and keeps going.
await click("Record");
await shows("No microphone is connected");
await picture("5-recording");
await click("Pause");
await shows("Paused at");
await click("Resume");
await wait(1500);
await click("Stop");
await shows("Discard");
await click("Discard");
await shows("No meetings yet");

await click("Dictionary");
await click("Add Word");
await type("Correct spelling", "Kural");
await click("Save");
await shows("Saved “Kural”");
await click("Undo");
await shows("No words yet");
await click("Add Word");
await type("Correct spelling", "Thirukkural");
await click("Save");
await shows("Thirukkural");
await picture("6-dictionary");
await click("Settings");
await shows("Speed on this PC");
await picture("7-settings");
await kural("back_up_now");
assert.equal((await kural("list_backups")).length, 1);
await click("Dark");
await until("dark", () => run(`document.documentElement.dataset.theme === "dark"`));
await click("Meetings");
await picture("8-dark");

// It is all still there after a restart.
app.kill();
await wait(3000);
app = start();
await connect();
await shows("No meetings yet");
assert.deepEqual((await kural("list_terms")).map((x) => x.term), ["Thirukkural"]);
assert.equal((await kural("state")).prefs.name, "Arun");
app.kill();
assert.deepEqual(problems, []);
console.log("Everything worked.");
process.exit(0);
