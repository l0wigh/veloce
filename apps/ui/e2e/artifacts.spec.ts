import { bot, DESKTOP, expect, PHONE, test } from "./veloce";
import { newConversation, say } from "./helpers";

/** A page that tries to get out, and writes what happened in its own DOM. */
const ESCAPE = `<!doctype html><meta charset="utf-8"><body>
<pre id="origin"></pre><pre id="fetch"></pre><pre id="parent"></pre><pre id="storage"></pre><pre id="cookie"></pre>
<script>
const out = (id, text) => (document.getElementById(id).textContent = text);
const attempt = async (id, run) => {
  try { out(id, "ok: " + (await run())); } catch (e) { out(id, "blocked: " + e.name); }
};
out("origin", String(self.origin));
attempt("fetch", async () => (await fetch("/api/session")).status);
attempt("parent", () => String(parent.document.querySelector("nav")));
attempt("storage", () => { localStorage.setItem("x", "1"); return localStorage.getItem("x"); });
attempt("cookie", () => "[" + document.cookie + "]");
</script>`;

const show = (name: string, content: string) => `!call show_html ${JSON.stringify({ name, content })}`;
const CHART = (n: number) => `<!doctype html><h1 id="v">chart ${n}</h1>`;

/** The page of the attempts, in the frame or on its own: what each one gave. */
async function attempts(look: (id: string) => ReturnType<import("@playwright/test").Page["locator"]>) {
  await expect(look("cookie")).not.toBeEmpty();
  await expect(look("storage")).not.toBeEmpty();
  await expect(look("fetch")).not.toBeEmpty();
  await expect(look("parent")).not.toBeEmpty();
  // An opaque origin, whatever the way it was opened.
  await expect(look("fetch")).toHaveText(/^blocked: /);
  await expect(look("storage")).toHaveText("blocked: SecurityError");
  await expect(look("cookie")).toHaveText("blocked: SecurityError");
  // In the frame the parent is another origin: refused. Alone, it is the page itself:
  // the interface is not there.
  await expect(look("parent")).toHaveText(/^(blocked: SecurityError|ok: null)$/);
  await expect(look("origin")).toHaveText("null");
}

test("a page that tries to escape from its sandbox finds nothing, in the frame and alone", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", show("Escape", ESCAPE));

  const frame = page.locator("iframe");
  await expect(frame).toHaveAttribute("sandbox", "allow-scripts");
  const inside = page.frameLocator("iframe");
  await attempts((id) => inside.locator(`#${id}`));
  await expect(inside.locator("#parent")).toHaveText("blocked: SecurityError");

  // The route alone, in a tab: the CSP gives the same sandbox.
  const src = (await frame.getAttribute("src"))!;
  expect(src).toMatch(/^\/api\/artifacts\/[0-9a-f]{64}$/);
  const tab = await page.context().newPage();
  const response = await tab.goto(src);
  expect(response!.headers()["content-security-policy"]).toContain("sandbox allow-scripts");
  await attempts((id) => tab.locator(`#${id}`));
  // The attempts that the policy refuses are reported by the browser: expected here.
  // Two reports of the console and one of the policy, for the frame and for the tab.
  await expect.poll(() => browsers.problems.length).toBeGreaterThanOrEqual(6);
  const reported = browsers.problems.splice(0);
  for (const line of reported) expect(line).toMatch(/Content Security Policy|connect-src|default-src|Refused|sandbox/i);
});

for (const [device, options] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`a page is a card with versions and keys (${device})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", show("Chart", CHART(1)));
    const first = page.locator("section.artifact").first();
    await expect(first.getByText("v1", { exact: true })).toBeVisible();
    await expect(page.frameLocator("iframe").locator("#v")).toHaveText("chart 1");
    for (const name of ["Full screen", "Open in a tab", "Download"]) {
      await expect(first.getByRole(name === "Full screen" ? "button" : "link", { name })).toBeVisible();
    }
    const open = first.getByRole("link", { name: "Open in a tab" });
    await expect(open).toHaveAttribute("target", "_blank");
    await expect(open).toHaveAttribute("rel", "noopener");
    await expect(first.getByRole("link", { name: "Download" })).toHaveAttribute("href", /\?download=1$/);

    // The same name again: v2, and v1 is folded, said replaced, and can be opened.
    await say(page, "atlas", show("Chart", CHART(2)));
    const cards = page.locator("section.artifact");
    await expect(cards).toHaveCount(2);
    await expect(cards.nth(1).getByText("v2", { exact: true })).toBeVisible();
    await expect(cards.nth(0).getByText("replaced by v2")).toBeVisible();
    await expect(cards.nth(0).locator("iframe")).toHaveCount(0);
    await expect(cards.nth(1).locator("iframe")).toHaveCount(1);
    await cards.nth(0).getByRole("button", { name: "Show" }).click();
    await expect(cards.nth(0).locator("iframe")).toHaveCount(1);
    await page.screenshot({ path: `/var/tmp/orion-shot/artifact-${device}.png` });

    // After a reload the versions are the same: nothing was kept by the server.
    await page.reload();
    await expect(page.locator("section.artifact")).toHaveCount(2);
    await expect(page.locator("section.artifact").nth(0).getByText("replaced by v2")).toBeVisible();
  });
}

test("in the installed application, a page has no key to a tab: the browser is not paired", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
  const page = await browsers.paired(PHONE);
  // As on an iPhone home screen; Android says it with `display-mode: standalone`.
  await page.addInitScript(() => Object.defineProperty(navigator, "standalone", { value: true }));
  await page.reload();
  await newConversation(page, "atlas");
  await say(page, "atlas", show("Chart", CHART(1)));
  const card = page.locator("section.artifact");
  await expect(card.getByRole("button", { name: "Full screen" })).toBeVisible();
  await expect(card.getByRole("link", { name: "Download" })).toBeVisible();
  await expect(card.getByRole("link", { name: "Open in a tab" })).toHaveCount(0);
});
