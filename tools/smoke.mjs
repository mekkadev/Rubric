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

/** Which page is open, by the numbers printed on it.
 *
 * Not the words: the paginator keeps a window of pages in the DOM and moves a
 * transform across them, so the text on either side of a turn is the same. The
 * folio is what actually says where the reader is. */
const folio = () =>
  page.evaluate(() =>
    [...document.querySelectorAll(".folio, [class*=folio]")]
      .map((el) => (el.textContent ?? "").trim())
      .join("|"),
  );

await step("turning a page moves to another page", async () => {
  const before = await folio();
  for (let i = 0; i < 3; i++) {
    await page.keyboard.press("ArrowRight");
    await page.waitForTimeout(320);
  }
  const after = await folio();
  // Walking without looking is how a page turn that quietly stopped working
  // goes unnoticed: nothing throws, the arrow key is simply swallowed.
  if (!before || before === after) throw new Error(`the page did not turn: still ${before}`);

  for (let i = 0; i < 3; i++) {
    await page.keyboard.press("ArrowLeft");
    await page.waitForTimeout(320);
  }
  if ((await folio()) !== before) throw new Error("going back did not return to the same page");
});

await step("the first page holds against going further back", async () => {
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("ArrowLeft");
    await page.waitForTimeout(110);
  }
  const first = await folio();
  await page.keyboard.press("ArrowLeft");
  await page.waitForTimeout(400);
  if ((await folio()) !== first) throw new Error("there was a page before the first one");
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
  // A stock chip is named for its paper and then described — "Paper, warm
  // white" — so it is matched by how it begins. Asking for the name exactly
  // matched nothing, and a loop that clicks nothing passes quietly.
  const papers = ["Automatic", "Linen", "Newsprint", "Sepia", "Dusk", "Slate", "Night", "Ink", "Paper"];
  const seen = new Set();
  for (const paper of papers) {
    const chip = page.getByRole("radio", { name: new RegExp(`^${paper}[,.]`) }).first();
    if (!(await chip.count())) throw new Error(`no chip for ${paper}`);
    await chip.click({ timeout: 6000 });
    await page.waitForTimeout(320);
    seen.add(await page.evaluate(() => getComputedStyle(document.body).backgroundColor));
  }
  // Nine papers that all paint the same colour would pass a walk and fail a
  // reader. Automatic follows another, so they are not all distinct.
  if (seen.size < 5) throw new Error(`nine papers produced ${seen.size} colours`);
});

await step("the type can be made bigger and smaller", async () => {
  // Through the control, not the accelerator: Cmd-plus is a menu item, and the
  // menu belongs to the shell, which is not here.
  const type = page.getByRole("radio", { name: "Type", exact: true }).first();
  if (await type.count()) {
    await type.click({ timeout: 6000 });
    await page.waitForTimeout(700);
  }
  const size = () =>
    page.evaluate(() =>
      parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--size-body")),
    );

  const start = await size();
  // A stepper's buttons are named for the action and the setting together,
  // because a panel holds several and "Larger" alone would name four of them.
  const larger = page.getByRole("button", { name: "Larger, Size", exact: true }).first();
  const smaller = page.getByRole("button", { name: "Smaller, Size", exact: true }).first();
  if (!(await larger.count()) || !(await smaller.count())) throw new Error("no size control");

  for (let i = 0; i < 3; i++) {
    await larger.click({ timeout: 6000 });
    await page.waitForTimeout(260);
  }
  const bigger = await size();
  if (!(bigger > start)) throw new Error(`the type did not grow: ${start} then ${bigger}`);

  for (let i = 0; i < 3; i++) {
    await smaller.click({ timeout: 6000 });
    await page.waitForTimeout(260);
  }
  if (!((await size()) < bigger)) throw new Error("the type did not shrink again");
  await page.keyboard.press("Escape");
  await page.waitForTimeout(500);
});

await step("the palette finds a word that is in the book", async () => {
  // Whatever a step before this one left open, closed: a sheet still standing
  // swallows the Escape below and the failure is reported here instead of
  // where it happened.
  await page.keyboard.press("Escape");
  await page.waitForTimeout(500);
  await page.keyboard.press("Meta+k");
  await page.waitForTimeout(800);
  await page.keyboard.type("rabbit");
  await page.waitForTimeout(1500);
  const rows = await page.locator(".palette__row").count();
  // "rabbit" is on the first page of the fixture. No rows means the search
  // stopped working, which nothing else here would notice.
  if (rows === 0) throw new Error("the palette found nothing for a word that is there");
  await page.keyboard.press("Escape");
  await page.waitForTimeout(400);
  if (await page.locator(".palette").count()) throw new Error("escape did not close the palette");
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
