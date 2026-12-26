---
title: 评测
sidebar_label: 评测
sidebar_position: 1
---

# 评测

一次提交会依据题目的 `problem_type`，通过评测器注册表解析出对应的评测器
（`dispatch.rs:15-20`），运行准备好的操作，并为每个测试点产出一个判定
（verdict）和一个分数（score）。赛制插件（ICPC、IOI）随后把这些逐测试点的结
果汇聚成一个提交判定和一个比赛得分。

## 判定与得分是分开的

`TestCaseVerdict` 同时带有 `verdict` 字段和 `score` 字段
（`evaluate.rs:516-527`），二者互不替代。在批处理评测器（batch evaluator）
下，得分由解析出的检查器（checker）通过 `interpret_fused_result` 产出：
`interpret` 调用返回一个分数，这个分数会原样落在判定上
（`interpret.rs:22-143`）。没有检查器的路径（`checker_format == "none"`，
即自定义"运行代码"场景）给出固定的 `1.0` 通过分，不做比对。因此在批处理
下，检查器给出的分数是部分得分到达聚合层的唯一途径。

交互题使用的通信评测器（communication evaluator）则完全不同：它自己得出分数，
不经过 `interpret_fused_result`，也不涉及检查器这套抽象。testlib 交互器的退出
码与 testlib 检查器的读法相同（`server-sdk/src/evaluator/testlib.rs`）。CMS 管
理程序（manager）的得分是其标准输出的第一行，由 `evaluator::credit` 读作 0 到
1 之间的数。分数不满 `1.0` 时，判定是 `Verdict::WrongAnswer`，而不是"部分通
过"。对管理程序和 testlib 程序都一样，超出该范围的分数是题目自身的故障，绝不会
被当作满分。

管理程序自身出错（以非零码退出、被其自身导致的信号终止，或未输出有效分数）
是本题的失败，直接成立（`PROBLEM_FAILED`），无论选手程序多早退出：选手程序
通常在管理程序评分之前就已退出，时间先后无法区分提前离开的选手程序和正常结
束的选手程序。只有选手程序自身的错误或协议上的证据才归咎于选手：崩溃、以非零码退
出或超出自身时间、内存限制的选手程序，无论管理程序随后如何（管理程序在崩溃的选
手程序留下的输入结束上断言失败很常见），都得到相应结果；管理程序在向已退出的选
手程序写入时被 SIGPIPE 终止（判为答案错误），或管理程序自己为过短的交互给出分数，例
如 `0`。

## 评分与题目类型是解耦的

评测器由 `problem_type` 通过注册表选定（`dispatch.rs:15-20`），这个选择
与赛制无关。赛制插件只负责把它收到的逐测试点判定和得分，折算成比赛得分：
ICPC 把它们压成全部通过或不通过，IOI 把它们汇总为子任务总分。交互题
（`interactive`）和通信题（`communication`）共用通信评测器，此外唯一的题型
`batch` 使用批处理评测器。无论哪种情况，产出的都是
同样形态的 `TestCaseVerdict`，ICPC 或 IOI 都以相同方式聚合。

## 赛制的真实程度

| 方面 | ICPC | IOI |
| --- | --- | --- |
| 部分得分 | 没有，每个测试点非全对即全错 | 有，通过子任务和检查器给出的小数分数 |
| 子任务 | 没有 | `group_min`（对应 CMS 的 GroupMin）、`all_or_nothing`（只有每个测试点都满分时才得满分）、`sum`（对应 CMS 的 Sum）、`group_mul`（对应 CMS 的 GroupMul） |
| 缺失的 CMS 功能 | 不适用 | 没有 GroupThreshold |
| 跨提交评分 | 最早通过的提交胜出，而不是最后一次 | 默认 `sum_best_subtask`（对应 CMS IOI 2017 plus）；`max_submission`、`best_tokened_or_last` |
| 平局判定 | 最后一次通过提交更早者靠前，再比较倒数第二次，依此类推（ICPC 全球总决赛、DOMjudge），仍相同则名次并列 | 默认 `equal_rank`（IOI 规则）；`sum_score_time` 与 `max_score_time` 依据用时打破平局 |
| 内置检查器的得分能力 | 二元 | 二元，只有通过 testlib 的分数检查器才能拿到部分得分 |
