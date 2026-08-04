/* Type-aware, because the rules worth having need to know what a value is:
 * a floating promise, an `await` on something that was never a promise, a
 * condition that is always true. Those are the mistakes that survive review
 * and a passing test suite.
 *
 * The interface is not covered by a test per component, so this is the pass
 * that reads every line of it. */

import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import typescript from "typescript-eslint";

export default typescript.config(
  // tools/ is plain node scripts outside the app's tsconfig, so the
  // type-aware rules have nothing to read them with.
  { ignores: ["dist/**", "target/**", "node_modules/**", "src-tauri/**", "tools/**"] },

  js.configs.recommended,
  ...typescript.configs.recommendedTypeChecked,
  // The `flat.` variants: the plain ones still declare plugins as an array,
  // which flat config will not take.
  reactHooks.configs.flat["recommended-latest"],

  {
    languageOptions: {
      parserOptions: {
        projectService: true,
        tsconfigRootDir: import.meta.dirname,
      },
    },
    rules: {
      /* A promise nobody waits for is a failure nobody hears. The narration
       * and import paths are full of them by design — `void` says so out
       * loud, and this makes the ones that do not say it visible. */
      "@typescript-eslint/no-floating-promises": "error",
      "@typescript-eslint/no-misused-promises": "error",

      /* An unused argument is often a signature that drifted. Leading
       * underscore is how this codebase already says "deliberately unused". */
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_" },
      ],

      /* Reading a browser API that may not exist and treating the answer as a
       * value is how a webview-only feature crashes everywhere else. */
      "@typescript-eslint/no-unnecessary-condition": "warn",

      /* The engine speaks through `invoke`, which is typed as unknown at the
       * boundary; the casts there are deliberate and checked by hand. */
      "@typescript-eslint/no-unsafe-assignment": "off",
      "@typescript-eslint/no-unsafe-member-access": "off",
      "@typescript-eslint/no-unsafe-call": "off",
      "@typescript-eslint/no-unsafe-return": "off",
      "@typescript-eslint/no-unsafe-argument": "off",

      /* An `async` that never awaits is how a function keeps a promise-shaped
       * signature its callers already depend on. Nothing is wrong with them. */
      "@typescript-eslint/require-await": "off",

      /* The three below are the React compiler's, and they describe a style
       * this interface deliberately does not follow. The paginator keeps its
       * geometry in refs precisely so a frame callback allocates nothing, and
       * reads them where the compiler would rather it did not; the effects
       * that set state are synchronising with the engine and the DOM, which
       * is what an effect is for. Turning them on would not find bugs here,
       * it would ask for the page turn to be rewritten. */
      "react-hooks/refs": "off",
      "react-hooks/set-state-in-effect": "off",
      "react-hooks/immutability": "off",

      /* The palette marks a search hit with U+0002 and U+0003, control
       * characters chosen because no book contains them. */
      "no-control-regex": "off",

      /* The Russian catalogue writes non-breaking spaces on purpose, and its
       * comments quote the strings they explain. */
      "no-irregular-whitespace": ["error", { skipComments: true, skipStrings: true }],

      /* Reports where React's compiler would have had to give up memoising.
       * The compiler is not enabled here, so this is a note about a build that
       * is not happening. */
      "react-hooks/preserve-manual-memoization": "off",
    },
  },

  {
    files: ["**/*.test.ts", "tools/**"],
    rules: {
      "@typescript-eslint/no-unnecessary-condition": "off",
    },
  },
);
