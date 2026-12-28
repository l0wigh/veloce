import { DESKTOP, expect, PHONE, bot, test } from "./veloce";

test.beforeEach(async ({ veloce }) => {
  await veloce.install({ atlas: bot("atlas") });
});

test("the link of `veloce open` pairs this browser", async ({ veloce, browsers }) => {
  const page = await browsers.paired();
  await expect(page).toHaveURL(`${veloce.url}/`);
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
});

test("a used link is refused, a typed code pairs", async ({ veloce, browsers }) => {
  const { url, code } = await veloce.pairing();
  const first = await browsers.open();
  await first.goto(url);
  await expect(first.getByRole("navigation")).toBeAttached();

  const second = await browsers.open(PHONE);
  await second.goto(url);
  await expect(second.getByRole("alert")).toContainText("does not work anymore");

  const fresh = await veloce.pairing();
  await second.getByLabel("Code").fill("AAAA-AAAA");
  await second.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(second.getByRole("alert")).toContainText("does not work anymore");
  await second.getByLabel("Code").fill(fresh.code.toLowerCase());
  await second.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(second.getByRole("navigation")).toBeAttached();
  expect(code).not.toBe(fresh.code);
});

test("add a device by QR code, then revoke it", async ({ browsers }) => {
  const desktop = await browsers.paired(DESKTOP);
  await desktop.goto("/settings/devices");
  await desktop.getByRole("button", { name: "Add a device" }).click();
  const qr = desktop.getByRole("img", { name: "QR code to connect a new device" });
  await expect(qr).toBeVisible();
  await expect.poll(() => qr.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBeGreaterThan(0);
  const link = await desktop.getByLabel("Or send yourself this link").inputValue();

  const phone = await browsers.open(PHONE);
  await phone.goto(link);
  await expect(phone.getByRole("navigation")).toBeAttached();
  await expect(desktop.getByText("This code has been used.")).toBeVisible();
  await expect(desktop.getByText("New device: Chrome (Android)")).toBeVisible();

  // Another code waits: removing a device cancels it.
  await desktop.getByRole("button", { name: "Add another device" }).click();
  await expect(qr).toBeVisible();

  await desktop.getByRole("button", { name: "Revoke", exact: true }).first().click();
  await desktop.getByRole("dialog").getByRole("button", { name: "Revoke" }).click();
  await expect(phone.getByRole("heading", { name: "Connect this device" })).toBeVisible();
  await expect(desktop.getByText("Chrome (Android)", { exact: true })).toBeHidden();
  await expect(desktop.getByText("This code has expired.")).toBeVisible();
  await expect(qr).toBeHidden();
  await phone.reload();
  await expect(phone.getByRole("heading", { name: "Connect this device" })).toBeVisible();
});
