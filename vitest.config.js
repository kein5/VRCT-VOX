import { defineConfig } from "vitest/config";
import { harnessModules } from "./src-ui/logics/test/harnessModules.ts";

// UI tests (src-ui, and Segal's in packages/segal). A config of its own keeps the app's Vite plugins
// (SVG, YAML, vanilla-extract) out of the test run: the tests read sources as text or load them
// through src-ui/logics/test/hookHarness.ts, and the rest run in plain Node.
export default defineConfig({
    // Sources that tests load with loadModule are built by Vite (src-ui/logics/test/harnessModules.ts),
    // so coverage and mutation testing see them.
    plugins: [harnessModules()],
    // JSX builds as the loaders built it before (Babel's automatic runtime): react/jsx-runtime,
    // without the development build's extra arguments.
    oxc: { jsx: { runtime: "automatic", development: false } },
    test: {
        include: ["src-ui/**/*.test.{js,mjs,ts}", "packages/segal/src/**/*.test.ts"],
        environment: "node",
        setupFiles: ["src-ui/logics/test/vitestSetup.ts"],
        // Spies (vi.spyOn) go back to the real functions before each test, as node:test's
        // context.mock did after each one.
        restoreMocks: true,
        // Windows CI runners have taken well over Vitest's default 5 s to start a cold test.
        testTimeout: 30_000,
        hookTimeout: 30_000,
        coverage: {
            provider: "v8",
            include: ["src-ui/**/*.{js,jsx,ts,tsx}", "packages/segal/src/**/*.{ts,tsx}"],
            // Left out: the sources that no unit test is for. mutator.config.mjs leaves the same
            // files out of mutation testing (docs/development.md, "UI tests (Vitest)").
            exclude: [
                // The tests, their harness and data, and type declarations.
                "src-ui/**/*.test.*",
                "packages/segal/src/**/*.test.*",
                "src-ui/logics/test/**",
                "src-ui/logics/_test_data.ts",
                "src-ui/**/*.d.ts",
                // Styles (vanilla-extract), and the style functions that only .css.ts files call.
                // They run once, in the build; the tests read the class names, they do not run them.
                "src-ui/**/*.css.ts",
                "packages/segal/src/**/*.css.ts",
                "src-ui/views/common_css/mixins.ts",
                // Pages that are looked at, not tested: the component catalog (Storybook's stories)
                // and the kit's sample page (kit-lab.html, on the development server only).
                "src-ui/views/kit_catalog/**",
                "src-ui/views/kit_lab/**",
                // Icon components that take no decision: a fixed drawing that passes its props on
                // to the svg, like the .svg images in views/assets.
                "src-ui/views/vr/VrLauncherIcons.tsx",
            ],
            reporter: ["text-summary", "json-summary", "html"],
            reportsDirectory: "build/coverage/ui",
        },
    },
});
