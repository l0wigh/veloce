import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import { registerServiceWorker, checkForUpdate } from "./lib/pwa";
import { client, session } from "./lib/stores";

mount(App, { target: document.getElementById("app")! });
void session.start();

// A server restarted (or updated) shows up as a new connection: check for a
// new interface too.
let wasOpen = false;
client.onStatus((status) => {
  if (status !== "open") return;
  const recovered = wasOpen;
  wasOpen = true;
  if (recovered) checkForUpdate();
});

// A phone coming back from sleep should not wait for the next retry.
addEventListener("online", () => client.wake());
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") {
    client.wake();
    checkForUpdate();
  }
});

if (import.meta.env.PROD) registerServiceWorker();
