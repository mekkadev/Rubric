/* pdf.js, kept entirely on disk.
 *
 * The application never makes a network request, so everything pdf.js would
 * otherwise fetch is bundled by Vite and handed to it from memory: the worker,
 * the CMaps a CJK file needs, the standard font data, and the WebAssembly that
 * decodes JBIG2, CCITT and JPEG 2000 images. That last one is not optional —
 * a scanned book is nearly always CCITT G4 or JBIG2, and without the wasm here
 * pdf.js cannot decode a single page of one.
 *
 * This module is the whole of the pdf.js surface. PdfPages.tsx calls what is
 * exported here and nothing else. */

import type {
  PDFDocumentProxy,
  PDFPageProxy,
  RenderTask,
  TextLayer,
} from "pdfjs-dist";
import workerSrc from "pdfjs-dist/build/pdf.worker.mjs?url";

type PdfJs = typeof import("pdfjs-dist");

let engine: Promise<PdfJs> | null = null;

/** pdf.js is a megabyte of JavaScript and most books are not PDFs, so it is
 * fetched the first time one is opened and not before. */
function pdfjs(): Promise<PdfJs> {
  if (!engine) {
    engine = import("pdfjs-dist").then((module) => {
      module.GlobalWorkerOptions.workerSrc = workerSrc;
      return module;
    });
  }
  return engine;
}

/* Emitted as assets by Vite and addressed by their own bare filenames, which is
 * how pdf.js asks for them. `eager` because these are URL strings, not code:
 * nothing is loaded until a file actually needs one. */
const BUNDLED: Record<string, string> = Object.assign(
  {},
  ...[
    import.meta.glob<string>("../../node_modules/pdfjs-dist/cmaps/*.bcmap", {
      query: "?url",
      import: "default",
      eager: true,
    }),
    import.meta.glob<string>("../../node_modules/pdfjs-dist/standard_fonts/*.{pfb,ttf}", {
      query: "?url",
      import: "default",
      eager: true,
    }),
    // Only the image decoders. The others in that directory belong to form
    // scripting, which this reader does not run.
    import.meta.glob<string>("../../node_modules/pdfjs-dist/wasm/{jbig2,openjpeg}.wasm", {
      query: "?url",
      import: "default",
      eager: true,
    }),
  ].map((group) =>
    Object.fromEntries(
      Object.entries(group).map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1), url]),
    ),
  ),
);

/** Serves pdf.js the auxiliary files it asks for, from the bundle rather than
 * from a URL. Passing this at all is what makes pdf.js route every such request
 * through the main thread instead of fetching one itself. */
class BundledData {
  async fetch({ filename }: { kind: string; filename: string }): Promise<Uint8Array> {
    const url = BUNDLED[filename];
    if (!url) throw new Error(`pdf.js asked for ${filename}, which is not bundled`);
    const response = await window.fetch(url);
    if (!response.ok) throw new Error(`could not read ${filename}`);
    return new Uint8Array(await response.arrayBuffer());
  }
}

/** Device pixels one canvas may hold — forty-eight megabytes of it. A letter
 * page filling a wide window at 2× is about ten million; a poster page at the
 * same ratio would be many times that, so past this the ratio comes down
 * rather than the allocation going up. */
const MAX_AREA = 12_000_000;
/** WebKit refuses a canvas with an edge much beyond this. */
const MAX_EDGE = 8_192;

export interface PageSize {
  /** Points, which are CSS pixels at scale 1. */
  width: number;
  height: number;
}

/** Where one page is to be drawn. */
export interface Sheet {
  canvas: HTMLCanvasElement;
  /** Container for the selectable text, when the file carries any. */
  text: HTMLElement | null;
  /** CSS pixels per point. */
  scale: number;
  /** What the page is painted on before its own marks go down. */
  ground: string;
}

export interface Drawing {
  /** Settles when the page is on the canvas or the work was cancelled, and
   * rejects when the page would not draw. */
  done: Promise<void>;
  cancel(): void;
}

export interface PdfFile {
  pages: number;
  /** The page's own size, in points. */
  size(index: number): Promise<PageSize>;
  draw(index: number, sheet: Sheet): Drawing;
  /** Let go of everything page `index` was holding. */
  release(index: number): void;
  close(): void;
}

/** Thrown when the file is encrypted. `wrong` distinguishes a password that was
 * refused from one that was never given. */
export class PdfLocked extends Error {
  readonly wrong: boolean;
  constructor(wrong: boolean) {
    super(wrong ? "the password was refused" : "a password is needed");
    this.name = "PdfLocked";
    this.wrong = wrong;
  }
}

/** Base64 as it crosses IPC. Throws on anything that is not base64, which is a
 * damaged store rather than a damaged book, but is handled the same way. */
export function decodeBase64(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i) & 0xff;
  return bytes;
}

export async function openPdf(bytes: Uint8Array, password?: string): Promise<PdfFile> {
  const lib = await pdfjs();

  // pdf.js takes the buffer over to the worker and leaves it detached, so each
  // attempt — and a second attempt is normal, once a password is known — gets
  // its own copy.
  const task = lib.getDocument({
    data: bytes.slice(),
    password,
    verbosity: lib.VerbosityLevel.ERRORS,
    BinaryDataFactory: BundledData,
  });

  let doc: PDFDocumentProxy;
  try {
    doc = await task.promise;
  } catch (error) {
    void task.destroy();
    const code = passwordCode(error);
    if (code !== null) throw new PdfLocked(code === lib.PasswordResponses.INCORRECT_PASSWORD);
    throw error;
  }

  const held = new Map<number, Promise<PDFPageProxy>>();

  const pageAt = (index: number): Promise<PDFPageProxy> => {
    const known = held.get(index);
    if (known) return known;
    const fetched = doc.getPage(index + 1);
    held.set(index, fetched);
    // A page that failed is not remembered as failed: a damaged file often
    // reads on the second attempt, and holding the rejection would refuse it.
    void fetched.catch(() => held.delete(index));
    return fetched;
  };

  return {
    pages: doc.numPages,

    async size(index) {
      const page = await pageAt(index);
      const view = page.getViewport({ scale: 1 });
      return { width: view.width, height: view.height };
    },

    draw(index, { canvas, text, scale, ground }) {
      let drawing: RenderTask | null = null;
      let layer: TextLayer | null = null;
      let stopped = false;

      const done = (async () => {
        const page = await pageAt(index);
        if (stopped) return;

        const view = page.getViewport({ scale });
        const ratio = pixelRatio(view.width, view.height);
        const drawn = ratio === 1 ? view : page.getViewport({ scale: scale * ratio });

        canvas.width = Math.max(1, Math.floor(drawn.width));
        canvas.height = Math.max(1, Math.floor(drawn.height));
        canvas.style.width = `${Math.round(view.width)}px`;
        canvas.style.height = `${Math.round(view.height)}px`;

        drawing = page.render({ canvas, viewport: drawn, background: ground });
        try {
          await drawing.promise;
        } catch (error) {
          // A cancelled render is the ordinary result of turning a page while
          // one is still being drawn.
          if (!cancelled(error)) throw error;
          return;
        }
        if (stopped || !text) return;

        // The text layer is what makes a selection, a lookup and a mark
        // possible on a page that is otherwise a picture. It carries no ink of
        // its own: the glyphs are transparent and sit over the drawing.
        text.replaceChildren();
        text.style.setProperty("--total-scale-factor", `${scale}`);
        layer = new lib.TextLayer({
          textContentSource: page.streamTextContent(),
          container: text,
          viewport: view,
        });
        await layer.render();
      })();

      return {
        // Rejects only on a page that genuinely would not draw; a cancelled
        // one settles quietly.
        done,
        cancel() {
          stopped = true;
          drawing?.cancel();
          layer?.cancel();
        },
      };
    },

    release(index) {
      const page = held.get(index);
      held.delete(index);
      void page?.then((loaded) => loaded.cleanup()).catch(() => undefined);
    },

    close() {
      held.clear();
      // The loading task owns the worker; destroying it takes the document,
      // every page still held, and the worker itself.
      void task.destroy().catch(() => undefined);
    },
  };
}

/** Device pixels per CSS pixel for a page this size: the display's own ratio,
 * held down to what one canvas may reasonably hold. */
function pixelRatio(width: number, height: number): number {
  const display = Math.max(1, window.devicePixelRatio || 1);
  const byArea = Math.sqrt(MAX_AREA / Math.max(1, width * height));
  const byEdge = MAX_EDGE / Math.max(1, width, height);
  return Math.max(0.5, Math.min(display, byArea, byEdge));
}

/** The `code` of a pdf.js PasswordException, or null if this was some other
 * failure. A missing code reads as 0, which is not the code for a refusal and
 * so asks for a password rather than reporting a wrong one. */
function passwordCode(error: unknown): number | null {
  if (typeof error !== "object" || error === null) return null;
  const named = error as { name?: unknown; code?: unknown };
  if (named.name !== "PasswordException") return null;
  return typeof named.code === "number" ? named.code : 0;
}

function cancelled(error: unknown): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    (error as { name?: unknown }).name === "RenderingCancelledException"
  );
}

/* ---- The stock the page is printed on ---------------------------------- */

export interface Stock {
  /** The paper colour itself. */
  paper: string;
  /** What to paint under the page so it lands on the paper colour. */
  ground: string;
  /** Whether the drawing has to be inverted to be read on this stock. */
  dark: boolean;
}

/** Read the current stock off the document element.
 *
 * A dark stock cannot simply be painted behind a scan: the scan carries its own
 * white ground and would be a torch in a dark room. The drawing is inverted in
 * CSS instead — `invert(1) hue-rotate(180deg)`, which turns luminance over and
 * puts the hues back, so a photograph stays roughly the colour it was. The
 * ground handed to pdf.js is therefore the colour that *becomes* the paper
 * after that filter, not the paper itself. */
export function readStock(): Stock {
  const style = getComputedStyle(document.documentElement);
  const paper = style.getPropertyValue("--paper").trim() || "#ffffff";
  const rgb = parseColour(paper);
  const dark = luminance(rgb) < 0.35;
  return {
    paper,
    ground: dark ? css(invert(hueRotate180(rgb))) : paper,
    dark,
  };
}

type Rgb = [number, number, number];

function parseColour(value: string): Rgb {
  const hex = value.replace("#", "");
  if (/^[0-9a-f]{3}$/i.test(hex)) {
    const at = (i: number) => parseInt(`${hex[i]}${hex[i]}`, 16) / 255;
    return [at(0), at(1), at(2)];
  }
  if (/^[0-9a-f]{6}$/i.test(hex)) {
    const at = (i: number) => parseInt(hex.slice(i, i + 2), 16) / 255;
    return [at(0), at(2), at(4)];
  }
  const numbers = value.match(/[\d.]+/g);
  if (numbers && numbers.length >= 3) {
    const at = (i: number) => Math.min(1, Math.max(0, Number(numbers[i]) / 255));
    return [at(0), at(1), at(2)];
  }
  return [1, 1, 1];
}

function luminance([r, g, b]: Rgb): number {
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** The matrix CSS uses for `hue-rotate(180deg)`. It is its own inverse, which
 * is what lets the ground be worked backwards from the paper. */
function hueRotate180([r, g, b]: Rgb): Rgb {
  return [
    -0.574 * r + 1.43 * g + 0.144 * b,
    0.426 * r + 0.43 * g + 0.144 * b,
    0.426 * r + 1.43 * g - 0.856 * b,
  ];
}

function invert([r, g, b]: Rgb): Rgb {
  return [1 - r, 1 - g, 1 - b];
}

function css(rgb: Rgb): string {
  const byte = (n: number) => Math.round(Math.min(1, Math.max(0, n)) * 255);
  return `rgb(${byte(rgb[0])}, ${byte(rgb[1])}, ${byte(rgb[2])})`;
}
