---
title: Pragmas in C and C++
sidebar_label: Pragmas in C and C++
sidebar_position: 4
---

# Pragmas in C and C++

NOI rules forbid setting compile options inside a source file, so by default a
C or C++ submission that uses `#pragma` is a compile error. `#pragma once` is
always allowed. The `optimize`, `target` and `target_clones` attributes are
refused too, in both the `__attribute__((...))` and the `[[gnu::...]]`
spelling.

A contestant whose submission is refused sees which line broke the rule in the
compile output.

```text
main.cpp:1: error: '#pragma GCC optimize("Ofast")' is not allowed
note: submissions here may not use #pragma (other than #pragma once) or the optimize and target attributes
```

## Choosing what to refuse

The setting is Pragmas, under C and under C++ in the standard languages
plugin's Compilation settings. Like every plugin setting it can be set for the
whole server, a contest, a problem or one problem inside a contest (see
[Plugin settings](./plugin-settings.md)).

| Value | What a submission may not use |
| --- | --- |
| Refuse every pragma | any `#pragma` other than `#pragma once`, and the three attributes |
| Refuse only optimization pragmas | `#pragma GCC optimize`, `#pragma GCC target` and the three attributes |
| Allow | nothing is refused |

Under either refusing value a submission may not use `#line` or
`#pragma GCC system_header`, since they would hide its lines from the check.

## What is checked

The check reads the contestant's own files twice, once as written and once
after the preprocessor has expanded its macros. A pragma built by a macro,
such as `_Pragma("GCC optimize(\"O3\")")`, is refused like one written out.
Lines from system headers and from the files a problem supplies, such as a
grader header, are never checked, and neither is a checker or an interactor.
