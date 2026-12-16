import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import { registerServiceWorker } from "./lib/pwa";
import { client, session } from "./lib/stores";

mount(App, { target: document.getElementById("app")! });
void session.start();

// A phone coming back from sleep should not wait for the next retry.
addEventListener("online", () => client.wake());
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") client.wake();
});

if (import.meta.env.PROD) registerServiceWorker();
