---
title: C/C++ 中的 #pragma
sidebar_label: C/C++ 中的 #pragma
sidebar_position: 4
---

# C/C++ 中的 #pragma

NOI 规定不得在源代码中自行指定编译选项，因此默认情况下，使用了 `#pragma` 的
C 或 C++ 提交会判为编译错误。`#pragma once` 始终允许。`optimize`、`target`
和 `target_clones` 属性同样禁止，无论写成 `__attribute__((...))` 还是
`[[gnu::...]]`。

被拒绝的提交会在编译信息中标出违规的行：

```text
main.cpp:1: error: '#pragma GCC optimize("Ofast")' is not allowed
note: submissions here may not use #pragma (other than #pragma once) or the optimize and target attributes
```

## 设置禁止的范围

在标准语言插件的“编译”设置中，C 和 C++ 各有一项“编译指令”。与其他插件设置
一样，可以分别在全局、比赛、题目或比赛中的某道题目上设置（见
[插件设置](./plugin-settings.md)）。

| 取值 | 提交中不能使用的内容 |
| --- | --- |
| 禁止所有 #pragma | 除 `#pragma once` 外的所有 `#pragma`，以及上述三个属性 |
| 仅禁止优化相关的 #pragma | `#pragma GCC optimize`、`#pragma GCC target` 以及上述三个属性 |
| 不限制 | 不做任何限制 |

只要开启了限制，提交中也不能使用 `#line` 和 `#pragma GCC system_header`，因为
它们会让检查看不到选手的代码。

## 检查的内容

检查会读两遍选手自己的文件：一遍是原样的源代码，一遍是预处理展开宏之后的结果。
用宏拼出来的 pragma，例如 `_Pragma("GCC optimize(\"O3\")")`，同样会被拒绝。
系统头文件和题目提供的文件（如交互库头文件）中的行不会被检查，检查器和交互器
也不受限制。
