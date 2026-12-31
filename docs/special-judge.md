# 在正式提交中使用特殊判题器

多解题、构造题和允许浮点误差的题目可以使用教师编写的 Python checker。九种语言的正式提交共用同一份 checker。Worker 对每个成功运行的用例调用一次 checker，并按题目版本的子任务权重累计得分。

## 教师发布接口

1. 调用 `Store::save_problem_draft_with_limits` 保存题面、样例、隐藏用例和选手程序限额。
2. 调用 `Store::set_draft_checker(&teacher, problem_id, revision, Some(source))` 配置 checker，源码上限为 64 KiB。传 `None` 可恢复文本比较。
3. 调用 `Store::publish_problem_draft`，使正式任务使用该版本的私有 checker 和用例。后续修改需发布新版本。题目作者可通过 `authored_problem_version` 读取旧版本的 checker。

checker 实现 `check(problem_input: str, expected: str, actual: bytes) -> bool`。`problem_input` 和 `expected` 是题包中的用例输入与参考答案，`actual` 是选手的原始 stdout。下例接受顺序不同的单词列表，并核对重复次数。

```python
def check(problem_input, expected, actual):
    return sorted(actual.split()) == sorted(expected.encode("utf-8").split())
```

返回 `True` 表示该用例通过，返回 `False` 表示答案错误。若 checker 抛出异常、返回非布尔值或超时，整次提交记为未计分的 `SystemError`，运维记录为 `checker_infrastructure`。选手程序自身的编译错误、运行错误和超时直接使用对应判定。

## Worker 与复跑

Worker 在独立的 [nsjail 沙箱](native-judge.md) 内运行 Python 检查器，限时 2 秒，内存限额 128 MiB。选手程序收到该用例的输入。`language_v1` 只调整选手的 CPU 时限与相应墙钟保护，Checker 使用自己的资源预算。checker 源码、参考答案与故障详情只在 Worker 的判题流程中使用。学生状态接口返回判定与分数。

IDE 的公开样例试跑使用对应版本的判题模式和公开样例。正式判定使用有效评测版本，校正重判沿用校正版的时限策略。教师 HTTP 配置和样例反馈见 [判题配置与校正重判](judge-admin-api.md)。用以下命令复跑从教师发布、正式提交到读取结果的 PostgreSQL 与原生沙箱验收。

```sh
python3 scripts/verify_core.py --only special_judge
```

## 行协议交互题

教师可以对草稿调用 `Store::set_draft_interactor`，发布后该程序与版本固定。每个用例启动独立的选手沙箱和交互器沙箱。交互器实现 Python 函数 `interact(problem_input, expected, send_line, read_line)`，通过这两个回调与选手交换 UTF-8 文本行，返回布尔值决定 AC 或 WA。选手 CPU 时限按题目版本和所选语言解析，交互器使用独立的资源组和对话预算。交互器独享隐藏输入和预期输出，选手只能读取交互器主动发出的内容。每个方向最多传输 64 KiB。交互器异常产生未计分的系统故障。使用 `python3 scripts/verify_core.py --only interactive_judge` 可验证 Python、C++、错误答案、超时和故障归因。
