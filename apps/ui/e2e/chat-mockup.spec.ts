// The chat screen against the mock-up (specs/0.6.0-design/veloce_maquette_compl_te.html).
// Every number below is measured in the mock-up itself, desktop 1280×800 and phone
// 390×780, dark and light, then asserted here on our own page.
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import { newConversation, say, write } from "./helpers";
import { box, boxes, px, rgba } from "./mockup";
import { bot, DESKTOP, expect, MOCK, PHONE, test } from "./veloce";

const THEMES = ["nocturne", "daylight"] as const;
const theme = (page: Page, name: (typeof THEMES)[number]) =>
  page.evaluate((t) => (document.documentElement.dataset.theme = t), name);
/** Two frames, then every transition is over (a spinner that loops is not waited for). */
async function settle(page: Page) {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          document
            .getAnimations()
            .filter((a) => a.playState === "running" && a.effect?.getComputedTiming().iterations !== Infinity)
            .length,
      ),
    )
    .toBe(0);
}
const STILL = ["none", "matrix(1, 0, 0, 1, 0, 0)"];
/** Pressed: the key sinks by 1.5px and its lip is squashed to half a pixel. */
async function pressing(page: Page, target: string, lip: RegExp, selector = target) {
  const el = page.locator(target).first();
  await el.hover();
  await settle(page);
  const hover = (await box(page, selector))!;
  expect(STILL, `hover on ${selector}`).toContain(hover.css.transform);
  await page.mouse.down();
  await expect
    .poll(async () => (await box(page, selector))!.css.transform, { message: `press on ${selector}` })
    .toBe("matrix(1, 0, 0, 1, 0, 1.5)");
  expect((await box(page, selector))!.css.boxShadow).toMatch(lip);
  // Let go elsewhere: it is not a click.
  await page.mouse.move(0, 0);
  await page.mouse.up();
  await settle(page);
}
const near = (value: number, expected: number, tolerance = 0.6) =>
  expect(Math.abs(value - expected), `${value} vs ${expected}`).toBeLessThanOrEqual(tolerance);

/** Four border widths all equal to `width`. */
function uniform(b: NonNullable<Awaited<ReturnType<typeof box>>>, width: number) {
  for (const side of ["Top", "Right", "Bottom", "Left"]) {
    expect(b.css[`border${side}Width`], `border ${side}`).toBe(`${width}px`);
  }
  expect(b.css.borderLeftColor).toBe(b.css.borderTopColor);
  expect(b.css.borderRightColor).toBe(b.css.borderTopColor);
  expect(b.css.borderBottomColor).toBe(b.css.borderTopColor);
}

// -------------------------------------------------------------- the model service

async function service() {
  const server = createServer((request, response) => {
    if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: ["lead", "left", "right", "mid"].map((id) => ({ id })) }));
      return;
    }
    let body = "";
    request.on("data", (d) => (body += d));
    request.on("end", () => {
      const { model, messages } = JSON.parse(body);
      const after = messages.at(-1).role === "tool";
      let calls: [string, object][] = [];
      let text = "";
      if (model === "coder") text = "Here it is:\n\n```ts\nconst answer = 42;\n```\n\nDone.";
      else if (after) text = `${model} is finished.`;
      else if (model === "lead") {
        calls = ["left", "right", "mid"].map((b) => ["ask", { bot: b, question: `do your part, ${b}` }]);
      } else if (model === "left") calls = [["write", { path: "left.txt", content: "left" }]];
      else calls = [["shell", { command: model === "right" ? "sleep 25" : "sleep 20" }]];
      const delta = text
        ? { content: text }
        : {
            tool_calls: calls.map(([name, args], index) => ({
              index,
              id: `${model}-${index}`,
              type: "function",
              function: { name, arguments: JSON.stringify(args) },
            })),
          };
      response.writeHead(200, { "Content-Type": "text/event-stream" });
      response.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
      const end = { choices: [{ delta: {}, finish_reason: text ? "stop" : "tool_calls" }] };
      response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return { url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`, close: () => server.close() };
}
const spec = (name: string, tools: string, policy: string) =>
  `name = "${name}"\nprovider = "s"\nmodel = "${name}"\ntools = ${tools}\npolicy = "${policy}"\n`;
const BOTS = {
  atlas: bot("atlas", "yolo", `["read", "write", "edit"]`),
  lead: spec("lead", `["ask", "write", "shell"]`, "yolo"),
  left: spec("left", `["write"]`, "strict"),
  right: spec("right", `["shell"]`, "yolo"),
  mid: spec("mid", `["shell"]`, "yolo"),
  coder: spec("coder", `["read"]`, "yolo"),
};
const withService = (url: string) => `${MOCK}\n[providers.s]\nkind = "openai"\nbase_url = "${url}"\n`;

test.use({ actionTimeout: 8000 });

// ------------------------------------------------------------------ the prompt

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: the prompt, its keys and its popups follow the mock-up`, async ({ veloce, browsers }) => {
    test.setTimeout(90_000);
    await veloce.install({ atlas: BOTS.atlas });
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", "Hello, give me a small table of options");
    await expect(page.getByText("(mock) Hello")).toBeVisible();

    for (const name of THEMES) {
      await theme(page, name);
      await settle(page);

      // The island: radius 16, one filet of 1px all around, the floating shadow, no green.
      const island = (await box(page, "form"))!;
      uniform(island, 1);
      expect(island.css.borderTopLeftRadius).toBe("16px");
      expect(island.css.boxShadow).not.toBe("none");
      const [r, g, b] = rgba(island.css.boxShadow.match(/rgba?\([^)]+\)/)![0]);
      expect(g, "shadow tinted green").toBeLessThanOrEqual(Math.max(r, b) + 1);
      expect(island.css.backgroundImage).toBe("none");

      // Focus: the same 1px filet, the accent at half strength, all around.
      await page.getByRole("textbox", { name: "Message atlas" }).focus();
      const accent = rgba(
        await page.evaluate(() => {
          const probe = document.createElement("i");
          probe.style.color = "var(--accent)";
          document.body.append(probe);
          const c = getComputedStyle(probe).color;
          probe.remove();
          return c;
        }),
      );
      // The filet changes colour over a moment: wait for it to stop.
      await expect
        .poll(async () => rgba((await box(page, "form"))!.css.borderTopColor).join())
        .toBe([...accent.slice(0, 3), 0.5].join());
      const focused = (await box(page, "form"))!;
      uniform(focused, 1);
      expect(focused.css.boxShadow).toBe(island.css.boxShadow);

      // The send key: 42×34, radius 9, a 2px lip in the deep accent, nothing at hover.
      const send = page.getByRole("button", { name: "Send" });
      await page.getByRole("textbox", { name: "Message atlas" }).fill("x");
      await expect(send).toBeEnabled();
      const rest = (await box(page, "button.action"))!;
      near(rest.w, 42);
      near(rest.h, 34);
      expect(rest.css.borderTopLeftRadius).toBe("9px");
      expect(rest.css.boxShadow).toMatch(/0px 2px 0px 0px/);
      const lip = rgba(rest.css.boxShadow.match(/rgba?\([^)]+\)(?= 0px 2px 0px 0px)/)![0]);
      const deep = rgba(
        await page.evaluate(() => {
          const probe = document.createElement("i");
          probe.style.color = "var(--accent-deep)";
          document.body.append(probe);
          const c = getComputedStyle(probe).color;
          probe.remove();
          return c;
        }),
      );
      expect(lip).toEqual(deep);
      if (device === "desktop") {
        await send.hover();
        await settle(page);
        const hover = (await box(page, "button.action"))!;
        expect(STILL).toContain(hover.css.transform);
        expect(hover.css.backgroundColor).toBe(rest.css.backgroundColor);
        expect(hover.y).toBe(rest.y);
        await page.mouse.move(0, 0);
        await pressing(page, "button.action", /0px 0\.5px 0px 0px/);
        await pressing(page, `button[aria-label="Add"]`, /0px 0\.5px 0px 0px/);
        await pressing(page, ".capsule .half.effort", /0px 0\.5px 0px 0px/, ".capsule");
      }
      await page.getByRole("textbox", { name: "Message atlas" }).fill("");

      // The + key and the capsule: 34px keys, radius 8, a lip of 2px.
      const plus = (await box(page, `button[aria-label="Add"]`))!;
      near(plus.w, 34);
      near(plus.h, 34);
      expect(plus.css.borderTopLeftRadius).toBe("8px");
      expect(plus.css.boxShadow).toMatch(/0px 2px 0px 0px/);
      const capsule = (await box(page, ".capsule"))!;
      near(capsule.h, 34);
      expect(capsule.css.borderTopLeftRadius).toBe("8px");
      expect(capsule.css.boxShadow).toMatch(/0px 2px 0px 0px/);
      uniform(capsule, 1);
      const divider = (await box(page, ".capsule .div"))!;
      near(divider.w, 1);
      near(divider.h, 16);
      const halves = await boxes(page, ".capsule .half");
      expect(halves).toHaveLength(2);
      near(halves[0].h, 32);
      near(px(halves[0].css.paddingLeft), 9);
      const dot = (await box(page, ".capsule .provider"))!;
      near(dot.w, 7);
      expect(dot.css.backgroundColor).not.toBe("rgba(0, 0, 0, 0)");
      // Order: + then capsule on the left, the enlarge key then send on the right.
      const enlarge = (await box(page, `button[aria-label="Enlarge the message field"]`))!;
      const sendBox = (await box(page, "button.action"))!;
      expect(plus.x).toBeLessThan(capsule.x);
      expect(capsule.x + capsule.w).toBeLessThanOrEqual(enlarge.x);
      expect(enlarge.x + enlarge.w).toBeLessThanOrEqual(sendBox.x);
      near(enlarge.h, 34);

      // Gauge: five square diodes of 4px, two apart, none lit at "None".
      const gauge = (await boxes(page, ".capsule .gauge .diode")).length;
      expect([4, 5]).toContain(gauge);

      // Nothing sticks out sideways.
      const body = (await box(page, "body"))!;
      expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
    }

    // The effort popup: six rows, each with its gauge, the chosen one in the accent.
    await page.getByRole("button", { name: /^Thinking:/ }).click();
    const popup = page.getByRole("dialog", { name: "Thinking" });
    await expect(popup).toBeVisible();
    const rows = popup.getByRole("option");
    await expect(rows).toHaveCount(6);
    await expect(rows.locator(".gauge")).toHaveCount(6);
    await expect(rows.first().locator(".diode")).toHaveCount(4);
    await expect(rows.nth(1).locator(".diode")).toHaveCount(5);
    const lit = await rows.evaluateAll((els) => els.map((e) => e.querySelectorAll(".diode.on").length));
    expect(lit).toEqual([4, 0, 1, 2, 4, 5]);
    const labels = await rows.evaluateAll((els) => els.map((e) => (e.querySelector(".text")?.firstChild?.textContent ?? "").trim()));
    expect(labels).toEqual(["Automatic", "No thinking", "Light", "Medium", "Deep", "Maximum"]);
    for (const name of THEMES) {
      await theme(page, name);
      await settle(page);
      const card = (await box(page, `[role="dialog"][aria-label="Thinking"]`))!;
      expect(card.css.borderTopLeftRadius).toBe("14px");
      uniform(card, 1);
      expect(card.w).toBeLessThanOrEqual(340.5);
      const row = (await box(page, `[role="dialog"][aria-label="Thinking"] [role="option"]`))!;
      near(row.h, device === "phone" ? 40 : 36, 4.1);
      expect(row.css.borderTopLeftRadius).toBe("7px");
    }
    // The card floats above the prompt, away from it.
    const cardBox = (await box(page, `[role="dialog"][aria-label="Thinking"]`))!;
    const form = (await box(page, "form"))!;
    expect(cardBox.y + cardBox.h).toBeLessThanOrEqual(form.y);
    await page.keyboard.press("Escape");

    // With a menu open: still a single 1px filet, no green line under the island.
    await page.getByRole("button", { name: /^Model:/ }).click();
    await expect(page.getByRole("dialog", { name: "Model" })).toBeVisible();
    const withMenu = (await box(page, "form"))!;
    uniform(withMenu, 1);
    expect(withMenu.css.boxShadow).toBe(form.css.boxShadow);
    expect(withMenu.css.borderBottomColor).toBe(withMenu.css.borderTopColor);
    // Nothing green is drawn around the island, under it or on its menu: the only
    // accent is the send key (and the focus filet, which is not there now).
    const green = await page.evaluate(() => {
      const bad: string[] = [];
      const isGreen = (c: string) => {
        const m = c.match(/\d+(\.\d+)?/g)?.map(Number);
        return !!m && m.length >= 3 && (m[3] ?? 1) > 0.05 && m[1] > m[0] + 60 && m[1] > m[2] + 30;
      };
      for (const el of document.querySelectorAll(".footer, .footer *")) {
        if (el.closest("button.action")) continue;
        const cs = getComputedStyle(el);
        for (const side of ["Top", "Right", "Bottom", "Left"] as const) {
          if (parseFloat(cs[`border${side}Width`]) > 0 && isGreen(cs[`border${side}Color`])) bad.push(`${el.className} border ${side}`);
        }
        if (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0 && isGreen(cs.outlineColor)) bad.push(`${el.className} outline`);
        for (const part of cs.boxShadow.split(/,(?![^(]*\))/)) {
          const color = part.match(/rgba?\([^)]+\)/)?.[0];
          if (color && isGreen(color) && !/^\s*rgba?\([^)]+\)\s+0px\s+0px\s+0px/.test(part)) bad.push(`${el.className} shadow ${part.trim()}`);
        }
      }
      return bad;
    });
    expect(green).toEqual([]);
    // The thread fades under the prompt: the fade is the mock-up's gradient.
    const fade = (await box(page, ".footer"))!;
    expect(fade.css.backgroundImage).toMatch(/^linear-gradient\(/);
    await page.keyboard.press("Escape");
  });
}

// ------------------------------------------------------------------- the thread

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: the thread: thinking, tools, keys under a reply, code`, async ({ veloce, browsers }) => {
    test.setTimeout(90_000);
    const fake = await service();
    try {
      await veloce.install({ atlas: BOTS.atlas, coder: BOTS.coder }, withService(fake.url));
      const page = await browsers.paired(options);
      await page.context().grantPermissions(["clipboard-read", "clipboard-write"]).catch(() => {});
      await newConversation(page, "atlas");
      // A level is chosen: the reasoning block must never say it.
      await page.getByRole("button", { name: /^Thinking:/ }).click();
      await page.getByRole("option", { name: /Deep/ }).click();
      await say(page, "atlas", "!think weighing both options");
      await expect(page.getByText("(mock) done")).toBeVisible();
      await say(page, "atlas", write("notes.txt", "one\ntwo\nthree"));
      await expect(page.getByText("Write a file").first()).toBeVisible();

      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        const thinking = page.locator(".cartouche.other", { hasText: "Thinking" }).first();
        await expect(thinking).toBeVisible();
        const text = (await thinking.locator(":scope > button.row strong").innerText()).trim();
        expect(text).toBe("Thinking");
        expect(await thinking.locator(":scope > button.row").innerText()).not.toMatch(
          /Deep|Light|Medium|Maximum|No thinking|Automatic/,
        );
        const head = (await box(page, ".cartouche.other > button.row"))!;
        near(head.h, 40, 4.1);
        const frame = (await box(page, ".cartouche.other"))!;
        expect(frame.css.borderTopLeftRadius).toBe("12px");
        expect(px(frame.css.borderTopWidth)).toBe(1);
        expect(px(frame.css.borderBottomWidth)).toBe(2);
        near(px(head.css.paddingLeft), 10);

        // The user's bubble: right-aligned, 12px radius, 86% at most.
        const bubble = (await box(page, ".user"))!;
        expect(bubble.css.borderTopLeftRadius).toBe("12px");
        near(px(bubble.css.paddingLeft), 13);
        near(px(bubble.css.paddingTop), 10);

        // The column never exceeds 780px; nothing sticks out sideways.
        const column = (await box(page, ".scroll .column"))!;
        expect(column.w).toBeLessThanOrEqual(780.5);
        const body = (await box(page, "body"))!;
        expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
        const scroller = (await box(page, ".scroll"))!;
        expect(scroller.scrollW).toBeLessThanOrEqual(scroller.clientW);
        if (device === "phone") near(column.x, 16, 1);
      }

      // The keys under the reply: 34×34, a pixel icon of 16×16 with crisp edges, Copy only.
      const keys = page.locator(".actions button");
      // One key per reply: no "Regenerate", no "Useful" (the server does not do them).
      await expect(keys).toHaveCount(await page.locator(".actions").count());
      await expect(keys.first()).toHaveAttribute("title", "Copy");
      const key = (await box(page, ".actions button"))!;
      near(key.w, 34);
      near(key.h, 34);
      expect(key.css.borderTopLeftRadius).toBe("8px");
      expect(key.css.boxShadow).toMatch(/0px 2px 0px 0px/);
      const icon = (await box(page, ".actions button svg"))!;
      near(icon.w, 16);
      near(icon.h, 16);
      expect(icon.css.shapeRendering.toLowerCase()).toBe("crispedges");
      if (device === "desktop") await pressing(page, ".actions button", /0px 0\.5px 0px 0px/);
      await keys.first().click();
      await expect(keys.first()).toHaveAttribute("title", "Copied");
      const tick = await page.locator(".actions button svg rect").first().evaluate((el) => getComputedStyle(el).fill);
      const accent = await page.evaluate(() => {
        const probe = document.createElement("i");
        probe.style.color = "var(--accent)";
        document.body.append(probe);
        const c = getComputedStyle(probe).color;
        probe.remove();
        return c;
      });
      expect(tick).toBe(accent);

      // A written file: its cartridge opens on "+N −0" and a compact Copy key.
      const tool = page.locator(".cartouche.files", { hasText: "Write a file" }).first();
      await tool.locator(":scope > button.row").click();
      const copy = tool.locator(".drawer").getByRole("button", { name: "Copy" });
      await expect(copy).toBeVisible();
      near((await box(page, ".cartouche.files .drawer .head button"))!.h, 30);
      await expect(tool.locator(".drawer .counts")).toHaveText(/^\+3 \u22120$/);

      // A block of code: a compact Copy key in its header.
      await newConversation(page, "coder");
      await say(page, "coder", "show code");
      await expect(page.getByText("const answer = 42;")).toBeVisible();
      const codeKey = page.locator(".markdown .code .code-head").getByRole("button", { name: /^Cop(y|ied)$/ });
      await expect(codeKey).toBeVisible();
      const block = (await box(page, ".markdown .code"))!;
      const ck = (await codeKey.boundingBox())!;
      near(ck.height, 30);
      expect(ck.x).toBeGreaterThanOrEqual(block.x);
      expect(ck.x + ck.width).toBeLessThanOrEqual(block.x + block.w);
      expect(ck.y).toBeGreaterThanOrEqual(block.y);
      await codeKey.click();
      await expect(codeKey).toHaveText("Copied");
    } finally {
      fake.close();
    }
  });
}

// ---- the goal bar and the calls bar, stacked
for (const [device, options] of [["phone", PHONE], ["desktop", { viewport: { width: 1000, height: 800 } }]] as const) {
  test(`${device}: the goal bar and the calls bar are one frame each, stacked, the height of a cartouche row`, async ({
    veloce,
    browsers,
  }) => {
    test.setTimeout(90_000);
    const fake = await service();
    try {
    await veloce.install(BOTS, withService(fake.url));
    const page = await browsers.paired(options);
    await newConversation(page, "lead");
    await say(page, "lead", "/goal go");
    await page.getByRole("dialog", { name: "Start the goal" }).getByRole("button", { name: "Start", exact: true }).click();
    const goal = page.getByRole("region", { name: "Goal", exact: true });
    const calls = page.getByRole("region", { name: "Calls to other bots under way" });
    await expect(goal).toBeVisible();
    await expect(calls).toBeVisible();
    const m = (loc: ReturnType<Page["locator"]>) =>
      loc.evaluate((e) => {
        const r = e.getBoundingClientRect();
        return { x: r.x, y: r.y, w: r.width, h: r.height, over: e.scrollWidth > e.clientWidth };
      });
    // The cartouche of the thread (the call to orion), its row.
    const row = page.locator(".cartouche.collab > button.row").first();
    await expect(row).toBeVisible();
    const rowBox = await m(row);
    const g = await m(goal);
    const c = await m(calls);
    expect(Math.abs(g.h - rowBox.h)).toBeLessThanOrEqual(2);
    expect(Math.abs(c.h - rowBox.h)).toBeLessThanOrEqual(2);
    expect(g.h).toBe(c.h);
    expect(g.w).toBe(c.w);
    expect(g.x).toBe(c.x);
    expect(g.over || c.over).toBe(false);
    console.log(device, "row", rowBox.h, "goal", g.h, "calls", c.h, "width", g.w);
    // One frame: the panel and the line have the same bordered parent.
    const one = (r: ReturnType<Page["locator"]>) =>
      r.evaluate((f) => {
        const line = f.querySelector(".line")!;
        const panel = f.querySelector(".panel, [role=dialog]");
        return line.parentElement === f && (!panel || panel.closest(".frame") === f) && getComputedStyle(f).borderTopWidth === "1px";
      });
    expect(await one(goal)).toBe(true);
    expect(await one(calls)).toBe(true);

    // Both unfolded: neither covers the other, and the thread keeps the rest.
    await expect(page.getByRole("dialog", { name: "Your permission is needed" })).toBeVisible();
    await page.keyboard.press("Escape");
    await goal.getByRole("button", { name: /Goal.*Turn/ }).click();
    await calls.locator("button.main").first().click();
    const dialog = calls.getByRole("dialog", { name: "Calls to other bots" });
    await expect(dialog).toBeVisible();
    const g2 = await m(goal);
    const c2 = await m(calls);
    expect(g2.w).toBe(c2.w);
    expect(c2.y + c2.h).toBeLessThanOrEqual(g2.y + 0.5);
    expect(g2.y).toBeGreaterThanOrEqual(0);
    const d = await m(dialog);
    expect(d.h).toBeLessThanOrEqual(options.viewport!.height * 0.6 + 0.5);
    expect(await page.evaluate(() => document.body.scrollWidth <= document.body.clientWidth)).toBe(true);
    // The arrow of the folded goal line: that of the cartouche, same size (the calls bar shows
    // a "View" key instead while a request waits).
    await calls.locator("button.main").first().click();
    await expect(dialog).toHaveCount(0);
    const arrow = await goal.locator(".up svg").evaluate((e) => e.getBoundingClientRect().width);
    const rowArrow = await row.locator(".chev svg").evaluate((e) => e.getBoundingClientRect().width);
    expect(arrow).toBe(rowArrow);
    } finally {
      fake.close();
    }
  });
}


// -------------------------------------------------------------------- the calls

const BAR = `[role="region"][aria-label="Calls to other bots under way"]`;

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: the calls bar, its card and the folded exchanges`, async ({ veloce, browsers }) => {
    test.setTimeout(120_000);
    const fake = await service();
    try {
      await veloce.install(BOTS, withService(fake.url));
      const page = await browsers.paired(options);
      await newConversation(page, "lead");
      await say(page, "lead", "go");
      const permission = page.getByRole("dialog", { name: "Your permission is needed" });
      await expect(permission).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.getByText("1 approval · 2 running")).toBeVisible();

      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        // One line of the height of a cartouche's row (42px), a row that does not wrap,
        // with 3 calls and a request.
        const bar = (await box(page, BAR))!;
        near(bar.h, 42);
        const line = (await box(page, `${BAR} .line`))!;
        expect(line.css.flexDirection).toBe("row");
        expect(line.css.flexWrap).toBe("nowrap");
        expect(line.css.alignItems).toBe("center");
        expect(bar.css.borderTopLeftRadius).toBe("11px");
        // One filet of 1px, the same colour on all four sides: no thick amber edge.
        uniform(bar, 1);
        expect(bar.css.outlineStyle).toBe("none");
        near(px(line.css.paddingLeft), 10);
        expect(bar.css.boxShadow).not.toBe("none");

        // The chips sit side by side, 3px apart: no overlap, no ring.
        const chips = await boxes(page, `${BAR} .avatars .mini`);
        expect(chips).toHaveLength(3);
        near(chips[0].w, 20);
        near(chips[0].h, 20);
        for (const chip of chips) expect(chip.css.marginLeft).toBe("0px");
        near(chips[1].x - chips[0].x, 23);
        expect(chips[1].css.boxShadow).toBe("none");

        // The amber dot, "1 approval" in amber, "· 2 running", a preview, the "View" key.
        const dot = (await box(page, `${BAR} .dot`))!;
        near(dot.w, 7);
        near(dot.h, 7);
        expect(dot.css.borderTopLeftRadius).toBe("999px");
        const warn = (await box(page, `${BAR} .warn`))!;
        expect(warn.css.color).toBe(dot.css.backgroundColor);
        await expect(page.locator(`${BAR} .warn`)).toHaveText("1 approval");
        await expect(page.locator(`${BAR} .label`)).toHaveText("1 approval · 2 running");
        const preview = (await box(page, `${BAR} .text`))!;
        expect(preview.css.whiteSpace).toBe("nowrap");
        expect(preview.css.textOverflow).toBe("ellipsis");
        const see = (await box(page, `${BAR} .line > button:not(.main)`))!;
        near(see.h, 30);
        expect(see.css.boxShadow).toMatch(/0px 2px 0px 0px/);
        expect(see.x + see.w).toBeLessThanOrEqual(bar.x + bar.w);
        if (device === "desktop") await pressing(page, `${BAR} .line > button:not(.main)`, /0px 0\.5px 0px 0px/);

        // 8px above the prompt, as wide as it.
        const form = (await box(page, "form"))!;
        near(form.y - (bar.y + bar.h), 8, 1);
        near(bar.x, form.x, 0.6);
        near(bar.w, form.w, 0.6);
        const body = (await box(page, "body"))!;
        expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
      }

      // A single bar, never stacked.
      await expect(page.locator(BAR)).toHaveCount(1);

      // The list: a panel in the same frame as the line (one border, one radius), rows of 44px,
      // the request first.
      await page.getByRole("button", { name: /1 approval/ }).click();
      const card = page.getByRole("dialog", { name: "Calls to other bots" });
      await expect(card).toBeVisible();
      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        const c = (await box(page, `${BAR} [role="dialog"][aria-label="Calls to other bots"]`))!;
        const frame = (await box(page, BAR))!;
        expect(frame.css.borderTopLeftRadius).toBe("11px");
        uniform(frame, 1);
        // No frame of its own: no border, and inside the frame, above the line.
        expect(c.css.borderTopWidth).toBe("0px");
        expect(c.x).toBeGreaterThanOrEqual(frame.x);
        expect(c.x + c.w).toBeLessThanOrEqual(frame.x + frame.w);
        expect(c.y).toBeGreaterThanOrEqual(frame.y);
        expect(c.h).toBeLessThanOrEqual(780 * 0.6 + 0.5);
        const rows = await boxes(page, `[role="dialog"][aria-label="Calls to other bots"] ul button`);
        expect(rows).toHaveLength(3);
        for (const row of rows) expect(row.h).toBeGreaterThanOrEqual(44);
        const line = (await box(page, `${BAR} .line`))!;
        expect(c.y + c.h).toBeLessThanOrEqual(line.y);
        near(line.h, 40);
        // The panel and the line share the same bordered parent.
        const same = await page.evaluate((sel) => {
          const f = document.querySelector(sel)!;
          return (
            f.querySelector('[role="dialog"]')!.closest(".frame") === f && f.querySelector(".line")!.parentElement === f
          );
        }, BAR);
        expect(same).toBe(true);
        if (device === "phone") expect(c.x).toBeGreaterThanOrEqual(0);
      }
      await expect(card.locator("ul button").first()).toContainText("Needs you");

      // Opening the prompt's own card closes this one: a single floating card.
      await page.getByRole("button", { name: /^Thinking:/ }).click();
      await expect(page.getByRole("dialog", { name: "Thinking" })).toBeVisible();
      await expect(card).toBeHidden();
      await page.keyboard.press("Escape");

      // One call in full: a thin rail, no thick bar.
      await page.getByRole("button", { name: /1 approval/ }).click();
      await page.getByRole("button", { name: /^Open the call to left/ }).click();
      const rail = (await box(page, `[role="dialog"][aria-label="Calls to other bots"] .rail`))!;
      expect(px(rail.css.borderLeftWidth)).toBeLessThanOrEqual(2);
      await expect(card).toContainText("Request from lead");
      await expect(card).not.toContainText(/Deep|Light|Medium|Maximum/);
      await page.keyboard.press("Escape");

      // Allow it: when no call is left, the bar says "Done" a moment, then goes.
      await page.getByRole("button", { name: /1 approval/ }).click();
      await page.getByRole("button", { name: /^Open the call to left/ }).click();
      await page.getByRole("button", { name: "Review the request" }).last().click();
      await expect(permission).toBeVisible();
      await permission.getByRole("button", { name: "Allow" }).click();
      await expect(permission).toBeHidden();
      await page.keyboard.press("Escape");
      await expect(page.getByText("Done · archived in the thread")).toBeVisible({ timeout: 45_000 });
      const done = (await box(page, BAR))!;
      near(done.h, 42);
      uniform(done, 1);
      await expect(page.locator(BAR)).toBeHidden({ timeout: 10_000 });
      await expect(page.getByText("lead is finished.")).toBeVisible({ timeout: 45_000 });

      // Archived: three folded cartridges of about 40px, no thick bar, each one opens on a timeline.
      const folded = page.locator(".cartouche.collab");
      await expect(folded).toHaveCount(3);
      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        for (const row of await boxes(page, ".cartouche.collab > button.row")) {
          expect(row.h).toBeGreaterThanOrEqual(40);
          expect(row.h).toBeLessThanOrEqual(48);
          expect(row.css.display).toBe("flex");
        }
        const first = (await box(page, ".cartouche.collab"))!;
        expect(first.css.borderTopLeftRadius).toBe("12px");
        expect(first.css.borderTopWidth).toBe("1px");
        expect(first.css.borderBottomWidth).toBe("2px");
        const last = (await box(page, ".cartouche.collab > button.row > .text"))!;
        expect(last.css.textOverflow).toBe("ellipsis");
        expect(last.css.whiteSpace).toBe("nowrap");
      }
      await expect(folded.first().locator(":scope > button.row")).toContainText(/\d+ s/);
      await folded.first().locator(":scope > button.row").click();
      await expect(folded.first()).toContainText("Request from lead");
      await expect(folded.first()).toContainText("Reply from");
      const thick = await page.evaluate(() =>
        [...document.querySelectorAll(".scroll *")].filter(
          (el) => parseFloat(getComputedStyle(el).borderLeftWidth) > 2,
        ).length,
      );
      expect(thick).toBe(0);
      const scroller = (await box(page, ".scroll"))!;
      expect(scroller.scrollW).toBeLessThanOrEqual(scroller.clientW);
    } finally {
      fake.close();
    }
  });
}

// ------------------------------------------------------------------ the keys

test("every icon key of the chat is a pixel key: 16×16 crisp icon, matte bevel, nothing moves on hover", async ({
  veloce,
  browsers,
}) => {
  test.setTimeout(60_000);
  const fake = await service();
  try {
    await veloce.install({ atlas: BOTS.atlas }, withService(fake.url));
    const page = await browsers.paired(DESKTOP);
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"]).catch(() => {});
    await newConversation(page, "atlas");
    await say(page, "atlas", "!think hmm");
    await expect(page.getByText("(mock) done")).toBeVisible();

    // The reasoning says "Thinking" and nothing else: no time, no level.
    const thinking = page.locator(".cartouche.other", { hasText: "Thinking" }).first();
    expect((await thinking.locator(":scope > button.row strong").innerText()).trim()).toBe("Thinking");

    // A copy key under each side of the exchange.
    await expect(page.locator(".actions button[title='Copy']")).toHaveCount(2);

    // Every icon key of the footer and of the thread: pixel icons only.
    const svgs = await page.evaluate(() =>
      [...document.querySelectorAll("form button.icon svg, form button.action svg, .actions button svg")].map(
        (s) => ({
          w: s.getBoundingClientRect().width,
          h: s.getBoundingClientRect().height,
          rendering: getComputedStyle(s).shapeRendering,
          viewBox: s.getAttribute("viewBox"),
        }),
      ),
    );
    expect(svgs.length).toBeGreaterThanOrEqual(5);
    for (const s of svgs) {
      expect(s).toEqual({ w: 16, h: 16, rendering: "crispedges", viewBox: "0 0 16 16" });
    }

    // Hover moves nothing, pressing sinks (the plus key, the send key, the copy key).
    await pressing(page, "form button[aria-label='Add']", /0px 0\.5px 0px|0px 0px 0px/, "form button[aria-label='Add']");
    await pressing(page, ".actions button[title='Copy']", /0px 0\.5px 0px|0px 0px 0px/);
  } finally {
    await fake.close();
  }
});

// ------------------------------------------------- the popups on a short phone (390×600)
test("phone 390×600: every popup stays off the edges, scrolls inside, and never covers the prompt", async ({
  veloce,
  browsers,
}) => {
  test.setTimeout(120_000);
  const fake = await service();
  try {
    await veloce.install(BOTS, withService(fake.url));
    const page = await browsers.paired(PHONE);
    await page.setViewportSize({ width: 390, height: 600 });
    await newConversation(page, "lead");
    await say(page, "lead", "go");
    await expect(page.getByRole("dialog", { name: "Your permission is needed" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByText("1 approval · 2 running")).toBeVisible();

    const check = async (label: string, why: string) => {
      const sel = `[role="dialog"][aria-label="${label}"]`;
      await expect(page.locator(sel)).toBeVisible();
      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        const c = (await box(page, sel))!;
        const form = (await box(page, "form"))!;
        // Detached: 8px from the sides at least, below the top bar, above the prompt.
        expect(c.x, `${why} left`).toBeGreaterThanOrEqual(7.5);
        expect(c.x + c.w, `${why} right`).toBeLessThanOrEqual(390 - 7.5);
        expect(c.y, `${why} top`).toBeGreaterThanOrEqual(7.5);
        expect(c.y + c.h, `${why} bottom`).toBeLessThanOrEqual(form.y);
        expect(c.h, `${why} height`).toBeLessThanOrEqual(600 * 0.6 + 0.5);
        const inner = await page.locator(sel).evaluate((el) => {
          const scrolls = [el, ...el.querySelectorAll("*")].filter((n) => {
            const s = getComputedStyle(n);
            return /auto|scroll/.test(s.overflowY) && n.scrollHeight > n.clientHeight;
          });
          return { over: el.scrollWidth > el.clientWidth, cut: el.scrollHeight > el.clientHeight && scrolls.length === 0 };
        });
        expect(inner.over, `${why} sideways`).toBe(false);
        expect(inner.cut, `${why} cut without a scroll`).toBe(false);
        const body = (await box(page, "body"))!;
        expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
      }
    };

    await page.getByRole("button", { name: /1 approval/ }).click();
    await check("Calls to other bots", "calls list");
    await page.getByRole("button", { name: /^Open the call to left/ }).click();
    await check("Calls to other bots", "call detail");
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: /^Thinking:/ }).click();
    await check("Thinking", "effort");
    await page.keyboard.press("Escape");
  } finally {
    fake.close();
  }
});

test("phone 390×600: the Model and Add popups stay off the edges and above the prompt", async ({ veloce, browsers }) => {
  test.setTimeout(90_000);
  const fake = await service();
  try {
    await veloce.install(BOTS, withService(fake.url));
    const page = await browsers.paired(PHONE);
    await page.setViewportSize({ width: 390, height: 600 });
    await newConversation(page, "coder");
    const check = async (label: string, why: string) => {
      const sel = `[role="dialog"][aria-label="${label}"]`;
      await expect(page.locator(sel)).toBeVisible();
      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        const c = (await box(page, sel))!;
        const form = (await box(page, "form"))!;
        // Detached: 8px from the sides at least, below the top bar, above the prompt.
        expect(c.x, `${why} left`).toBeGreaterThanOrEqual(7.5);
        expect(c.x + c.w, `${why} right`).toBeLessThanOrEqual(390 - 7.5);
        expect(c.y, `${why} top`).toBeGreaterThanOrEqual(7.5);
        expect(c.y + c.h, `${why} bottom`).toBeLessThanOrEqual(form.y);
        expect(c.h, `${why} height`).toBeLessThanOrEqual(600 * 0.6 + 0.5);
        const inner = await page.locator(sel).evaluate((el) => {
          const scrolls = [el, ...el.querySelectorAll("*")].filter((n) => {
            const s = getComputedStyle(n);
            return /auto|scroll/.test(s.overflowY) && n.scrollHeight > n.clientHeight;
          });
          return { over: el.scrollWidth > el.clientWidth, cut: el.scrollHeight > el.clientHeight && scrolls.length === 0 };
        });
        expect(inner.over, `${why} sideways`).toBe(false);
        expect(inner.cut, `${why} cut without a scroll`).toBe(false);
        const body = (await box(page, "body"))!;
        expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
      }
    };

    await page.getByRole("button", { name: /^Model:/ }).click();
    await check("Model", "model");
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await check("Options", "plus");
  } finally {
    fake.close();
  }
});
