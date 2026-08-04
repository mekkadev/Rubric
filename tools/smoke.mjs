/**
 * Walks the whole interface once and fails if it complained on the way.
 *
 * Not a substitute for judgement about how the thing looks: it only asserts
 * that every destination opens, every control answers, and nothing was written
 * to the console or asked for and not found. That is the class of breakage a
 * unit test cannot see and a person notices immediately.
 *
 *     npm run build && npm run preview &
 *     npm run smoke
 */
import { chromium } from "playwright";

const ORIGIN = process.env.ORIGIN ?? "http://localhost:4173/";
const SIZE = { width: 1600, height: 1000 };

const problems = [];
let stage = "start";

// CHROMIUM names a browser already on the machine, for a checkout that has one
// but not the build this Playwright would fetch for itself.
const browser = await chromium.launch({
  args: ["--no-sandbox", "--hide-scrollbars"],
  ...(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {}),
});
const context = await browser.newContext({ viewport: SIZE, colorScheme: "light" });
const page = await context.newPage();

page.on("console", (message) => {
  if (message.type() === "error" || message.type() === "warning") {
    problems.push(`${stage}: console.${message.type()}: ${message.text().slice(0, 200)}`);
  }
});
page.on("pageerror", (error) => problems.push(`${stage}: threw ${String(error).slice(0, 200)}`));
page.on("response", (response) => {
  if (response.status() >= 400) {
    problems.push(`${stage}: ${response.status()} for ${response.url().slice(0, 140)}`);
  }
});

/** Run a step, and treat a step that throws as a finding rather than an end. */
async function step(name, body) {
  stage = name;
  try {
    await body();
  } catch (error) {
    problems.push(`${name}: ${String(error).split("\n")[0].slice(0, 200)}`);
  }
  await page.waitForTimeout(400);
}

/** The reader's foot only shows itself when the pointer comes near it. */
const foot = async () => {
  await page.mouse.move(SIZE.width / 2, SIZE.height - 40);
  await page.waitForTimeout(400);
};

await step("load", async () => {
  await page.goto(ORIGIN, { waitUntil: "networkidle" });
  await page.waitForTimeout(2200);
  if (!(await page.locator("#root *").count())) throw new Error("nothing rendered");
});

for (const label of ["Library", "Reading log", "Catalogues", "Quotations", "Find", "Import", "Settings"]) {
  await step(`open ${label}`, async () => {
    const button = page.getByRole("button", { name: label }).first();
    if (!(await button.count())) throw new Error("no such place on the rail");
    await button.click({ timeout: 8000 });
    await page.waitForTimeout(800);
    await page.keyboard.press("Escape");
  });
}

await step("open a book", async () => {
  await page.getByRole("button", { name: "Library" }).first().click();
  await page.waitForTimeout(700);
  await page
    .getByRole("button", { name: /^(continue reading|start reading)/i })
    .first()
    .click({ timeout: 8000 });
  await page.waitForTimeout(2200);
});

await step("turn pages, and past the first one", async () => {
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press("ArrowRight");
    await page.waitForTimeout(200);
  }
  // Further back than there are pages: the edge must hold rather than throw.
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("ArrowLeft");
    await page.waitForTimeout(120);
  }
});

await step("every tab of the settings", async () => {
  await foot();
  await page.getByRole("button", { name: /^settings$/i }).first().click({ timeout: 8000 });
  await page.waitForTimeout(900);
  // Exactly, not by substring: "Setting" is inside "Settings", and the loose
  // match reached for the rail button behind the sheet instead of the tab.
  for (const tab of ["Paper", "Type", "Setting", "Reading", "Speech"]) {
    const chip = page
      .getByRole("radio", { name: tab, exact: true })
      .or(page.getByRole("button", { name: tab, exact: true }))
      .first();
    if (await chip.count()) {
      await chip.click({ timeout: 6000 });
      await page.waitForTimeout(600);
    }
  }
});

await step("every paper", async () => {
  const back = page
    .getByRole("radio", { name: "Paper", exact: true })
    .or(page.getByRole("button", { name: "Paper", exact: true }))
    .first();
  if (await back.count()) {
    await back.click();
    await page.waitForTimeout(400);
  }
  for (const paper of ["Automatic", "Linen", "Newsprint", "Sepia", "Dusk", "Slate", "Night", "Ink", "Paper"]) {
    const chip = page.getByRole("radio", { name: paper, exact: true }).first();
    if (await chip.count()) {
      await chip.click({ timeout: 6000 });
      await page.waitForTimeout(260);
    }
  }
  await page.keyboard.press("Escape");
});

await step("the palette finds something", async () => {
  await page.keyboard.press("Meta+k");
  await page.waitForTimeout(800);
  await page.keyboard.type("rabbit");
  await page.waitForTimeout(1200);
  await page.keyboard.press("Escape");
});

await step("a narrow window, and back", async () => {
  await page.setViewportSize({ width: 700, height: 620 });
  await page.waitForTimeout(1200);
  await page.keyboard.press("ArrowRight");
  await page.waitForTimeout(500);
  await page.setViewportSize(SIZE);
  await page.waitForTimeout(1000);
});

await context.close();
await browser.close();

if (problems.length) {
  console.error(`the interface complained ${problems.length} time(s):`);
  for (const problem of problems) console.error(`  ${problem}`);
  process.exit(1);
}
console.log("the interface walked through without a word");
