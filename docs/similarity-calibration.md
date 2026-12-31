# 用实题校验结构相似性

这里测量参考解的结构相似性，输入是有人工标签的题目对。判题 CPU 倍率使用独立的九语言运行数据，复测命令见[原生时限标定](native-judge.md)。

由教师先看题面、输入输出约束和预期算法，为每对题目独立标注是否值得作为同类题复核。保留相似代码但任务不同、题意相近但实现不同、不同语言、短模板等样本，按题目家族划分调参与验收数据。每条记录代表一对题，每侧提供 1–8 份 Python 或 C++ 参考解。教师可在本地保存 JSON Lines，参考解无需上传。

```json
{"related":false,"left":[{"language":"python3","source":"print(1)"}],"right":[{"language":"cpp","source":"int main(){}"}]}
```

```sh
cargo run --locked --release --bin codenexus-eval-similarity -- labeled-pairs.jsonl
```

工具逐条调用当前版本的 `compare_problems`，报告只包含汇总计数。候选准确率是所有候选中人工正例的比例，召回率的分母包括所有人工正例，误报率的分母包括所有人工负例。覆盖率是有足够证据的题目对比例。证据不足的正例和负例另行计数，分母为零的指标返回 `null`。上例的两份程序语言不同，覆盖率为零。真实题库的指标取决于实际提供的标注集。
