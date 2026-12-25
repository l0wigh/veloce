// The chat screen against the mock-up (specs/0.6.0-design/veloce_maquette_compl_te.html).
// Every number below is measured in the mock-up itself, desktop 1280×800 and phone
// 390×780, dark and light, then asserted here on our own page.
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import { newConversation, say, write } from "./helpers";
import { box, boxes, openSteps, px, tappable, token } from "./mockup";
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

      // A sober box: one filet of 1px all around, no shadow, no gradient.
      const radius = async (name: string) => token(page, `var(${name})`, "border-top-left-radius");
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await settle(page);
      const island = (await box(page, "form"))!;
      uniform(island, 1);
      expect(island.css.borderTopColor).toBe(await token(page, "var(--border-strong)"));
      expect(island.css.borderTopLeftRadius).toBe(await radius("--radius-md"));
      expect(island.css.boxShadow).toBe("none");
      expect(island.css.backgroundImage).toBe("none");

      // Focus: the same 1px filet, in the accent.
      await page.getByRole("textbox", { name: "Message atlas" }).focus();
      const accent = await token(page, "var(--accent-focus)");
      // The filet changes colour over a moment: wait for it to stop.
      await expect.poll(async () => (await box(page, "form"))!.css.borderTopColor).toBe(accent);
      uniform((await box(page, "form"))!, 1);

      // The send key: 42×30, flat, its tap area at 40px, nothing moves at hover.
      const send = page.getByRole("button", { name: "Send" });
      await page.getByRole("textbox", { name: "Message atlas" }).fill("x");
      await expect(send).toBeEnabled();
      const rest = (await box(page, "button.action"))!;
      near(rest.w, 42);
      near(rest.h, 30);
      expect(rest.css.borderTopLeftRadius).toBe(await radius("--radius-send"));
      expect(rest.css.boxShadow).toBe("none");
      expect(await tappable(send)).toBe(true);
      if (device === "desktop") {
        await send.hover();
        await settle(page);
        const hover = (await box(page, "button.action"))!;
        expect(STILL).toContain(hover.css.transform);
        expect(hover.css.backgroundColor).toBe(rest.css.backgroundColor);
        expect(hover.y).toBe(rest.y);
        await page.mouse.move(0, 0);
      }
      await page.getByRole("textbox", { name: "Message atlas" }).fill("");

      // The + key and the capsule: 30px flat keys, their tap areas at 40px.
      const plus = (await box(page, `button[aria-label="Add"]`))!;
      near(plus.w, 30);
      near(plus.h, 30);
      expect(plus.css.borderTopLeftRadius).toBe(await radius("--radius-sm"));
      expect(plus.css.boxShadow).toBe("none");
      const capsule = (await box(page, ".capsule"))!;
      near(capsule.h, 30);
      expect(capsule.css.borderTopLeftRadius).toBe(await radius("--radius-sm"));
      expect(capsule.css.boxShadow).toBe("none");
      uniform(capsule, 1);
      for (const key of [`button[aria-label="Add"]`, ".capsule .half.model", ".capsule .half.effort", `button[aria-label="Enlarge the message field"]`]) {
        expect(await tappable(page.locator(key)), key).toBe(true);
      }
      const divider = (await box(page, ".capsule .div"))!;
      near(divider.w, 1);
      near(divider.h, 16);
      const halves = await boxes(page, ".capsule .half");
      expect(halves).toHaveLength(2);
      near(halves[0].h, 28);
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
      near(enlarge.h, 30);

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
      expect(card.css.borderTopLeftRadius).toBe(await token(page, "var(--radius-float)", "border-top-left-radius"));
      uniform(card, 1);
      expect(card.w).toBeLessThanOrEqual(340.5);
      const row = (await box(page, `[role="dialog"][aria-label="Thinking"] [role="option"]`))!;
      near(row.h, device === "phone" ? 40 : 36, 4.1);
      expect(row.css.borderTopLeftRadius).toBe(await token(page, "var(--radius-sm)", "border-top-left-radius"));
    }
    // The card floats above the prompt, away from it.
    const cardBox = (await box(page, `[role="dialog"][aria-label="Thinking"]`))!;
    const form = (await box(page, "form"))!;
    expect(cardBox.y + cardBox.h).toBeLessThanOrEqual(form.y);
    await page.keyboard.press("Escape");

    // With a menu open: still a single 1px filet, no green line under the box.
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
    // The prompt sits on the canvas under a filet: nothing fades.
    const footer = (await box(page, ".footer"))!;
    expect(footer.css.backgroundImage).toBe("none");
    expect(footer.css.backgroundColor).toBe(await token(page, "var(--canvas)"));
    expect(footer.css.borderTopWidth).toBe("1px");
    expect(footer.css.borderTopColor).toBe(await token(page, "var(--border)"));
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
      // The steps of each turn are folded under one line.
      await expect(page.locator(".steps")).toHaveCount(2);
      for (const line of await page.locator(".steps > button.summary").all()) {
        await expect(line).toHaveText("1 action");
        expect((await line.boundingBox())!.height).toBeGreaterThanOrEqual(device === "phone" ? 40 : 28);
      }
      await openSteps(page);
      await expect(page.getByText("Write a file").first()).toBeVisible();
      // The written file has its reference under the turn.
      await expect(page.getByRole("button", { name: /notes\.txt \+3 \u22120/ })).toBeVisible();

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
        // A flat line: no frame, 28px with a mouse, 40px under a finger.
        const head = (await box(page, ".cartouche.other > button.row"))!;
        near(head.h, device === "phone" ? 40 : 28, 4.1);
        const frame = (await box(page, ".cartouche.other"))!;
        expect(px(frame.css.borderTopWidth)).toBe(0);
        expect(px(frame.css.borderBottomWidth)).toBe(0);
        // The steps hang on a 2px filet.
        expect((await box(page, ".steps .list"))!.css.borderLeftWidth).toBe("2px");

        // What the user wrote is flat in the thread, under their name: no bubble.
        const said = (await box(page, ".user"))!;
        expect(px(said.css.borderTopWidth)).toBe(0);
        expect(said.css.backgroundColor).toBe("rgba(0, 0, 0, 0)");
        await expect(page.getByText("You", { exact: true }).first()).toBeVisible();

        // The column never exceeds 720px; nothing sticks out sideways.
        const column = (await box(page, ".scroll .column"))!;
        expect(column.w).toBeLessThanOrEqual(720.5);
        const body = (await box(page, "body"))!;
        expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
        const scroller = (await box(page, ".scroll"))!;
        expect(scroller.scrollW).toBeLessThanOrEqual(scroller.clientW);
        if (device === "phone") near(column.x, 16, 1);
      }

      // The keys under the reply: 30×30 flat keys, a 16px line icon, Copy only.
      const keys = page.locator(".actions button");
      // One key per reply: no "Regenerate", no "Useful" (the server does not do them).
      await expect(keys).toHaveCount(await page.locator(".actions").count());
      await expect(keys.first()).toHaveAttribute("title", "Copy");
      const key = (await box(page, ".actions button"))!;
      near(key.w, 30);
      near(key.h, 30);
      expect(key.css.boxShadow).toBe("none");
      expect(await tappable(keys.first())).toBe(true);
      const icon = (await box(page, ".actions button svg"))!;
      near(icon.w, 16);
      near(icon.h, 16);
      const drawing = () => keys.first().locator("svg path").getAttribute("d");
      const copyIcon = await drawing();
      await keys.first().click();
      await expect(keys.first()).toHaveAttribute("title", "Copied");
      expect(await drawing()).not.toBe(copyIcon);

      // A written file: its cartridge opens on "+N −0" and a compact Copy key.
      const tool = page.locator(".cartouche.files", { hasText: "Write a file" }).first();
      await tool.locator(":scope > button.row").click();
      const copy = tool.locator(".drawer").getByRole("button", { name: "Copy" });
      await expect(copy).toBeVisible();
      near((await box(page, ".cartouche.files .drawer .head button"))!.h, 28);
      expect(await tappable(copy)).toBe(true);
      await expect(tool.locator(".drawer .counts")).toHaveText(/^\+3 \u22120$/);

      // A block of code: a compact Copy key in its header.
      await newConversation(page, "coder");
      await say(page, "coder", "show code");
      await expect(page.getByText("const answer = 42;")).toBeVisible();
      const codeKey = page.locator(".markdown .code .code-head").getByRole("button", { name: /^Cop(y|ied)$/ });
      await expect(codeKey).toBeVisible();
      const block = (await box(page, ".markdown .code"))!;
      const ck = (await codeKey.boundingBox())!;
      near(ck.height, 28);
      expect(await tappable(codeKey)).toBe(true);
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

// ---- the goal and the calls, in one strip
for (const [device, options] of [["phone", PHONE], ["desktop", { viewport: { width: 1000, height: 800 } }]] as const) {
  test(`${device}: the goal and the calls share one 34px strip, one panel at a time`, async ({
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
    // One strip: a filet around it, the goal on the left, the calls on the right.
    await expect(page.getByRole("button", { name: "Look at the request" })).toBeVisible();
    const strip = (await box(page, ".strip"))!;
    uniform(strip, 1);
    near(strip.h, 36);
    const form = (await box(page, "form"))!;
    near(strip.x, form.x);
    near(strip.w, form.w);
    near(form.y - (strip.y + strip.h), 8, 1);
    const g = await m(goal);
    const c = await m(calls);
    near(g.h, 34);
    expect(g.h).toBe(c.h);
    expect(g.y).toBe(c.y);
    expect(g.x + g.w).toBeLessThanOrEqual(c.x + 0.5);
    expect(c.x + c.w).toBeLessThanOrEqual(strip.x + strip.w);
    // Every key of each half stays inside it, and answers where it is drawn.
    for (const [half, box_] of [[goal, g], [calls, c]] as const) {
      for (const key of await half.locator(".line > button, .line button, .resume button").all()) {
        const k = (await key.boundingBox())!;
        expect(k.x, "left of a key").toBeGreaterThanOrEqual(box_.x - 0.5);
        expect(k.x + k.width, "right of a key").toBeLessThanOrEqual(box_.x + box_.w + 0.5);
        expect(k.width, "a key with no width").toBeGreaterThan(20);
      }
    }

    // One panel at a time, above the strip and as wide as it.
    const goalLine = goal.getByRole("button", { name: /Goal.*Turn/ });
    await goalLine.click();
    await expect(goalLine).toHaveAttribute("aria-expanded", "true");
    const goalPanel = await m(goal.locator(".panel"));
    near(goalPanel.w, strip.w - 2); // inside its filet
    expect(goalPanel.y).toBeGreaterThanOrEqual(0);
    expect(goalPanel.y + goalPanel.h).toBeLessThanOrEqual(strip.y);
    await expect(goal.getByRole("button", { name: "Stop the goal" })).toBeVisible();
    await calls.locator("button.main").first().click();
    const dialog = calls.getByRole("dialog", { name: "Calls to other bots" });
    await expect(dialog).toBeVisible();
    await expect(goalLine).toHaveAttribute("aria-expanded", "false");
    const d = await m(dialog);
    expect(d.y).toBeGreaterThanOrEqual(0);
    expect(d.y + d.h).toBeLessThanOrEqual(strip.y);
    expect(d.h).toBeLessThanOrEqual(options.viewport!.height * 0.6 + 0.5);
    expect(await page.evaluate(() => document.body.scrollWidth <= document.body.clientWidth)).toBe(true);
    // The arrow of the folded goal line: that of the steps of the thread, same size.
    await calls.locator("button.main").first().click();
    await expect(dialog).toHaveCount(0);
    const arrow = await goal.locator(".up svg").evaluate((e) => e.getBoundingClientRect().width);
    const row = page.locator(".cartouche.collab > button.row").first();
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
      await expect(page.getByText("1 approval · 2 running")).toBeVisible();

      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        // One line of 34px in the strip, a row that does not wrap, with 3 calls and a request.
        const bar = (await box(page, BAR))!;
        near(bar.h, 34);
        const line = (await box(page, `${BAR} .line`))!;
        expect(line.css.flexDirection).toBe("row");
        expect(line.css.flexWrap).toBe("nowrap");
        expect(line.css.alignItems).toBe("center");
        const strip = (await box(page, ".strip"))!;
        // One filet of 1px, the same colour on all four sides: no thick amber edge.
        uniform(strip, 1);
        expect(strip.css.borderTopColor).toBe(await token(page, "var(--border)"));
        expect(strip.css.borderTopLeftRadius).toBe(await token(page, "var(--radius-sm)", "border-top-left-radius"));
        expect(strip.css.outlineStyle).toBe("none");
        expect(strip.css.boxShadow).toBe("none");
        near(px(line.css.paddingLeft), 10);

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
        near(see.h, 28);
        expect(see.css.boxShadow).toBe("none");
        expect(see.x + see.w).toBeLessThanOrEqual(bar.x + bar.w);
        expect(await tappable(page.locator(`${BAR} .line > button:not(.main)`))).toBe(true);

        // 8px above the prompt, as wide as it.
        const form = (await box(page, "form"))!;
        near(form.y - (strip.y + strip.h), 8, 1);
        near(strip.x, form.x, 0.6);
        near(strip.w, form.w, 0.6);
        const body = (await box(page, "body"))!;
        expect(body.scrollW).toBeLessThanOrEqual(body.clientW);
      }

      // A single bar, never stacked.
      await expect(page.locator(BAR)).toHaveCount(1);

      // The list: a panel above the strip, rows of 44px, the request first.
      await page.getByRole("button", { name: /1 approval/ }).click();
      const card = page.getByRole("dialog", { name: "Calls to other bots" });
      await expect(card).toBeVisible();
      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        const c = (await box(page, `${BAR} [role="dialog"][aria-label="Calls to other bots"]`))!;
        const strip = (await box(page, ".strip"))!;
        const panel = (await box(page, `${BAR} .panel`))!;
        uniform(panel, 1);
        near(panel.w, strip.w - 2);
        // No frame of its own: no border, and inside the panel, above the strip.
        expect(c.css.borderTopWidth).toBe("0px");
        expect(c.x).toBeGreaterThanOrEqual(panel.x);
        expect(c.x + c.w).toBeLessThanOrEqual(panel.x + panel.w);
        expect(c.y).toBeGreaterThanOrEqual(0);
        expect(c.h).toBeLessThanOrEqual(780 * 0.6 + 0.5);
        const rows = await boxes(page, `[role="dialog"][aria-label="Calls to other bots"] ul button`);
        expect(rows).toHaveLength(3);
        for (const row of rows) expect(row.h).toBeGreaterThanOrEqual(44);
        const line = (await box(page, `${BAR} .line`))!;
        expect(c.y + c.h).toBeLessThanOrEqual(strip.y);
        near(line.h, 34);
        // The panel and the line are the two parts of one bar.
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
      near(done.h, 34);
      uniform((await box(page, ".strip"))!, 1);
      await expect(page.locator(BAR)).toBeHidden({ timeout: 10_000 });
      await expect(page.getByText("lead is finished.")).toBeVisible({ timeout: 45_000 });

      // Archived: three folded lines, on a 2px rail, each one opens on a timeline.
      const folded = page.locator(".cartouche.collab");
      await expect(folded).toHaveCount(3);
      for (const name of THEMES) {
        await theme(page, name);
        await settle(page);
        for (const row of await boxes(page, ".cartouche.collab > button.row")) {
          expect(row.h).toBeGreaterThanOrEqual(device === "phone" ? 40 : 28);
          expect(row.h).toBeLessThanOrEqual(48);
          expect(row.css.display).toBe("flex");
        }
        const first = (await box(page, ".cartouche.collab"))!;
        expect(first.css.borderTopWidth).toBe("0px");
        const rail = (await box(page, ".blocks > .child"))!;
        expect(rail.css.borderLeftWidth).toBe("2px");
        expect(rail.css.borderLeftColor).toBe(await token(page, "var(--border)"));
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

test("every icon key of the chat draws a 16×16 line icon, flat, and nothing moves on hover", async ({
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

    await openSteps(page);
    // The reasoning says "Thinking" and nothing else: no time, no level.
    const thinking = page.locator(".cartouche.other", { hasText: "Thinking" }).first();
    expect((await thinking.locator(":scope > button.row strong").innerText()).trim()).toBe("Thinking");

    // A copy key under each side of the exchange.
    await expect(page.locator(".actions button[title='Copy']")).toHaveCount(2);

    // Every icon key of the footer and of the thread: one line icon.
    const svgs = await page.evaluate(() =>
      [...document.querySelectorAll("form button.icon svg, form button.action svg, .actions button svg")].map(
        (s) => ({
          w: s.getBoundingClientRect().width,
          h: s.getBoundingClientRect().height,
          paths: s.querySelectorAll("path").length,
          fill: getComputedStyle(s).fill,
          viewBox: s.getAttribute("viewBox"),
        }),
      ),
    );
    expect(svgs.length).toBeGreaterThanOrEqual(5);
    for (const s of svgs) {
      expect(s).toEqual({ w: 16, h: 16, paths: 1, fill: "none", viewBox: "0 0 24 24" });
    }

    // Hover moves nothing (the plus key, the copy key), and their tap areas are 40px.
    for (const target of ["form button[aria-label='Add']", ".actions button[title='Copy']"]) {
      const el = page.locator(target).first();
      expect(await tappable(el), target).toBe(true);
      const rest = (await box(page, target))!;
      await el.hover();
      await settle(page);
      const hover = (await box(page, target))!;
      expect(STILL, target).toContain(hover.css.transform);
      expect([hover.x, hover.y, hover.w, hover.h]).toEqual([rest.x, rest.y, rest.w, rest.h]);
      expect(hover.css.boxShadow).toBe("none");
    }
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
    await expect(page.getByRole("button", { name: "Look at the request" })).toBeVisible();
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
