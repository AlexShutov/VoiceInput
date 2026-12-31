import { listen } from "@tauri-apps/api/event";

interface ToastPayload {
  text: string;
  kind?: string;
}

const hud = document.getElementById("hud");

async function main(): Promise<void> {
  if (!hud) return;
  await listen<ToastPayload>("client://hud", (ev) => {
    hud.textContent = ev.payload.text;
    hud.className = ev.payload.kind ?? "";
  });
  await listen<string>("client://toast", (ev) => {
    hud.textContent = ev.payload;
    hud.className = "";
  });
}

void main();
