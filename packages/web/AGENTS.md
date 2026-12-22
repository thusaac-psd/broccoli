# Web app and plugin frontends

These rules cover `packages/web`, `packages/web-sdk` and every
`plugins/<plugin>/frontend`.

## Stack

- `packages/web` uses React 19, React Router 7 in framework mode (SPA,
  `ssr: false`) on Vite 8, Tailwind, TanStack Query, Monaco and Radix UI.
- Routing is file-system based through `@react-router/fs-routes`, with
  `packages/web/src/routes.ts` adding an explicit catch-all extension route.
- `packages/web-sdk` is a published TypeScript package built with `tsdown`; the
  web app and plugin frontends build against it.
- Unit tests are `*.test.ts` files run by `pnpm test` (`node --test` with type
  stripping), so a tested module may use the `@/` alias only in `import type`;
  runtime imports must be packages or relative `.ts` paths.
- The browser checks fail on a mocked API answer the server never gives: a field
  it does not send, one it always sends left out, the wrong status
  (`packages/web/e2e/answers.ts`, from the OpenAPI document). Correct the mock,
  or the document with `just gen-api`. A plugin's own mocks are typed by its
  contract.
- Keep changes aligned with the existing React Router 7 file-based structure.
- Do not describe the frontend as "plain Vite React" in docs or code comments;
  this package uses React Router's framework tooling on top of Vite.
- Preserve the existing Tailwind/Radix/component patterns already in
  `packages/web`.
- Be careful with exported package entrypoints in `packages/web-sdk`, since its
  `package.json` exposes multiple subpaths, and plugin bundles resolve them
  through `SDK_SHARED_DEPS` in `packages/web/plugins/shared-deps.ts`.
- A page that changed something says what it changed (`useAnnounceChange`),
  never which queries to read again. Every query has its line in
  `packages/web/src/lib/reads.ts`, which names what changes it; a query without
  one does not compile.
- `pnpm lint` enforces the import boundary, the server clock, lazy Monaco and
  KaTeX, query failures shown through `QueryView`, translated text, labelled
  controls and exhaustive switches. Each message says what to use instead.

## Layout for real data

Every page and plugin page is designed for a contest of 500 contestants, 50
problems and thousands of submissions, not for the three rows of a demo.

- **Design from the user's flow, not as a stack of cards.** Decide what the
  person on the page is trying to do (find one record, triage a queue, compare
  rows, act on many at once) and pick the shape that serves it: a dense table,
  list + detail, tabs, or compact rows that expand. A column of cards that each
  take a screen's height is not a layout.
- **At most one dynamic list per view.** A list that can grow (records,
  findings, history, results) is the one long thing on its page, tab or pane. A
  second one goes in its own tab, a list + detail pane, or its own page, never
  stacked below the first.
- **A list the data model leaves unbounded pages on the server** (records,
  submissions, judgements, test cases). Use `useServerTable` from
  `@broccoli/web-sdk/hooks` with `DataTable`, or `PaginatedList` with the
  response's `pagination` (both from `@broccoli/web-sdk/ui`), and a search or
  filter where people look for one record. Never fetch everything and page it in
  the browser, and never cap a fetch.
- **A list bounded by one record that can still run long** (a record's findings,
  a config's errors, a result's refused names) shows its first items with
  `ShowMoreList` / `useShowMore` from `@broccoli/web-sdk/ui`, or sits in a
  capped-height scroll area.
- **Name records, never ids.** Show a problem by its title and label, a contest
  by its title, a user by their name, in filters and pickers too.
- **Write UI text the way a mature product does.** Labels over sentences, and no
  paragraph that restates what the page or a control already shows. Keep text
  that genuinely helps: a consequence the person cannot see (what a bulk delete
  keeps, that a change applies to every server), a format they must follow, or
  what to do next. That is a judgement for each line, not a rule to strip
  everything; when in doubt, ask whether a first-time setter would miss it.
  Longer explanations belong in the docs site. An empty state or an error says
  what happened and what to do in one short line.
- **No decoration that only says "this is a page".** A page title is plain text
  through `PageLayout`, with no icon beside it (the sidebar already names the
  page) and no subtitle that restates the title ("Manage users", "Every
  submission across the platform"). `PageLayout`'s `leading` slot is for a
  control, such as a back link. No icon in a tinted circle or square above a
  heading, no hero blurb, no card whose only job is to hold one line of text,
  and no card inside a card or dialog.
- **Dense by default.** A list is rows, not a grid of cards: a bordered `ul`
  with `divide-y` and `px-3 py-2` rows, or a table with `py-2` cells. A row fits
  on one line where it can (a name and its username side by side, not stacked).
  Counters are one strip of compact cells (`text-xs` label, `text-lg` value),
  not a row of tall cards with icons. Section headings inside a page are
  `text-sm font-semibold`; spacing between blocks is `gap-4`, never a stacked
  `mb-4` on top of a parent's gap. A dialog that holds a long table is wide
  enough (`max-w-5xl`) that its cells do not wrap.
- **Things that stack get a gap.** Two bordered blocks that sit one above the
  other are siblings in a `space-y-*` or `gap-*` parent, never touching. A
  filter or button sizes to its label (`w-auto`, with a `max-w-*` cap) rather
  than a fixed width that cuts the label off with "…".

## Chinese

- **Chinese reads as written by a native speaker, not translated.** Write zh-CN
  for a Chinese competitive-programming audience in natural Simplified Chinese,
  with the terms 洛谷, Codeforces 中文站 and OI use
  (题目, 测试点, 评测, 提交记录, 排行榜, 封榜, 选手, 子任务, 交互库, 特判/检查器),
  not a word-for-word rendering of the English. Shorter is better; match the
  tone of the English, not its sentence structure.
- **Chinese is typeset, not just translated.** The web SDK's base CSS strips
  letter-spacing and caps styling from Chinese text, lifts anything under 12px
  to 12px, drops fake italics and caps bold at 600. Don't fight it: no
  `tracking-*` or `uppercase` to make a label look like a label in Chinese, and
  no text under 12px for anything a contestant must read. Hierarchy comes from
  size and colour; most Chinese system faces have only a regular and a bold
  weight, so `font-medium` on Han text renders regular.

## Before calling UI done

Look at it with long data (hundreds of rows, long names), in English and
Chinese, at phone width, and as each role that sees it. The
`broccoli-web-screenshots` skill drives the browser.
