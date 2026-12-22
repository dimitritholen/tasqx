# Desktop e2e and benchmarks

## Swapping `dist/` does not change what Playwright measures
- Symptom: an A/B benchmark of two frontend builds, run by copying one build into `apps/tasqx-desktop/dist` before `npx playwright test`, gives the same numbers for both.
- Cause: `e2e/global-setup.ts` always rebuilds `dist` from the current source with `vite build` before any spec runs (D304), so the copied build is overwritten.
- Fix: for a comparison, run Playwright with a config whose `globalSetup` starts the daemon bridge but skips the build, kept outside the repo, and point `vite preview --outDir` (or the copy) at each build in turn. Interleave the builds in one session; the machine drifts by 10 to 20 ms between sessions.
- Source: tasqx task #133, 2026-12-20, `apps/tasqx-desktop/e2e/global-setup.ts`.

## Testing Library's `getByLabelText` also finds a button by its `aria-label`
- Symptom: `getByLabelText('Search')` throws "Found multiple elements" once the top bar has a Search button.
- Cause: it matches `aria-label` on any element, not only form fields with a `<label>`.
- Fix: `getByLabelText('Search', { selector: 'input' })`, or `getByRole('textbox', { name: 'Search' })`.
- Source: @testing-library/react with Vitest, tasqx task #133, 2026-12-20, `src/screens/Memory.test.tsx`.

## Playwright's `getByText` finds what was just typed in a textarea
- Symptom: a test types in a field, presses the button, waits for `getByText(<the typed text>)`, then reads the store and sometimes finds the old value (2 of 20 runs).
- Cause: React mirrors a controlled textarea's value into its text content, so the locator matches the field itself at once, before the write has landed.
- Fix: wait for something only the written item has (its mark, a button named after it), or for the field to be empty, before reading the store.
- Source: tasqx task #113, 2026-12-21, `apps/tasqx-desktop/e2e/tasks.spec.ts`.
