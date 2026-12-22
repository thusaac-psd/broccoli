---
name: broccoli-docs
description:
  Use when writing or updating any Broccoli documentation page (a CLI, plugin,
  SDK, contest, deployment or host platform feature), for contestants,
  volunteers, organizers, operators, plugin developers or maintainers.
---

# Broccoli docs

All Broccoli docs live on the Docusaurus site under `website/` and ship in
English and Simplified Chinese.

Read `docs/authoring/house-style.md` first: voice, punctuation, the never-do
list and the bilingual rules for every page. Then pick the audience. A subject
is not an audience, and one subject often becomes several pages.

| Audience                       | Sidebar section    | Also read                         |
| ------------------------------ | ------------------ | --------------------------------- |
| Contestants and volunteers     | Using Broccoli     | [user.md](user.md)                |
| People building on the SDKs    | Building plugins   | [plugin-dev.md](plugin-dev.md)    |
| People working on the platform | Internals          | [maintainer.md](maintainer.md)    |
| Contest organizers and setters | Running contests   | the house style's organizer rules |
| People deploying a server      | Operating Broccoli | the house style's operator rules  |

- Take every command, flag, path and behavior from the source.
- Write the English page, then the Chinese mirror with identical code blocks.
- For a diagram, use `broccoli-diagrams`.
- Finished means `cd website && pnpm clear && pnpm build` passes.
