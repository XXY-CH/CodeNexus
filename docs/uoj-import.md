# 迁移 UOJ 历史数据

运行环境需要 Python 3.10+、MariaDB 或 MySQL 客户端，以及 PostgreSQL 的 `psql`。在项目根目录运行：

```sh
export UOJ_MYSQL_COMMAND='["mariadb","--defaults-extra-file=/path/to/uoj-client.cnf","app_uoj233"]'
export UOJ_PSQL_COMMAND='["psql","service=codenexus_archive"]'
python3 scripts/uoj_import.py import --instance app_uoj233-2026-12-03
python3 scripts/uoj_import.py verify --instance app_uoj233-2026-12-03
```

两个环境变量接受 JSON 参数数组。源库通过数据库参数选择，目标库可使用 `PGSERVICE` 或 PostgreSQL 的连接参数。凭据通过客户端配置文件或 PostgreSQL 的密码文件提供。源账号需要读取所列的源表并取得 `LOCK TABLES` 权限。导入账号需要创建 schema 和表，或拥有既有归档对象。对账账号需要归档 schema 的 `USAGE`、表的 `SELECT` 以及创建临时表的权限。

源 DDL 使用 MyISAM。CLI 通过一个连接加读锁并采集数据，释放源锁后再写 PostgreSQL。读锁会等待现有写入，并让所选表的写入等待采集完成。可以用源数据库的静态副本执行迁移。CLI 在内存中生成快照，容量随导入数据大小增长。

## 归档内容

`codenexus_uoj_history.archive` 以 `(source_instance, entity, source_key)` 作为主键。实体名沿用源表名，源键是按原主键顺序排列的 JSON 数组。`record.raw` 保留原字段，`record.diagnostics` 记录该行的异常或待补证项。`_snapshot` 记录源表结构和对账计数。

| 源实体 | 归档内容 |
| --- | --- |
| `user_info` | 用户名、源账号分组、评分、通过题数、注册时间、签名 |
| `problems`、`problems_contents`、`problems_permissions`、`problems_tags` | 题目、HTML 和 Markdown 原文、隐藏标志、权限关系、标签和源配置 |
| `submissions` | 提交者、题目、比赛、分数、时间、状态、隐藏标志、原始内容和判题结果；二进制判题结果保留为十六进制 |
| `contests`、`contests_problems`、`contests_permissions`、`contests_registrants`、`contests_submissions` | 比赛、题目关联、权限、考生、参赛及名次、计分提交和罚时 |

源 `TIMESTAMP` 以 UTC 从客户端读取。`DATETIME` 保留原字符串和源站时间语义。源表类型保存在快照元数据中。缺失的引用、异常可见性、无法确认的练习归属和缺失的题面均记入诊断。给定 DDL 缺少可判定题目所有者的字段，题目记录因此标记 `owner_unmapped`，权限关系原样保留。题目评测数据和提交内容引用可能位于源站文件系统，本次归档将其标为未提供或未验证。CLI 只读取数据库。额外表和未采集字段以名称列入报告，字段值留在源库。账号密码、令牌、邮箱、IP 和私信均留在源库。

归档是历史只读数据源。导入只创建归档，显式映射可以另行激活部分在线账号和题目版本。归档包含隐藏题面和提交，查询权限应只授予获准访问历史数据的角色。用于审计的 HTML 应按原始文本处理。

## 重跑、对账与恢复

一次导入在一个 PostgreSQL 事务内完成。相同实例名和相同快照允许原样重跑。对账按源键逐行比较所有已采集字段、诊断和源结构元数据，能够检测缺行、多行和改值。源行或档案变化后，导入和对账对原实例均返回非零，原档案保持不变。源数据更新时可用新的实例名导入独立快照。目标归档损坏时，恢复备份并重新对账，或以新实例名从可信源快照重新导入。连接中断或导入事务失败后可原命令重跑。

## Fixture 验收

在临时源库加载 `app_uoj233.sql` 建库，再向 `app_uoj233` 加载 `app_uoj233.synthetic.sql`。预期有 2 个用户、2 道题、2 条题面、4 条提交、1 场比赛、1 条比赛题目关联、1 名考生和 1 条计分提交。原 DDL 中三个纳入范围的关联表在 synthetic fixture 里为空，报告保留零行计数。可在临时库改动一条源提交分数，确认旧实例拒绝导入，随后还原分数并再次对账。

## 激活在线账号与练习题版本

先运行应用的 `Store::init` 创建在线表，完成归档对账，再准备独立的激活清单。下例假定合成归档实例名为 `fixture`。

```json
{
  "instance": "fixture",
  "accounts": [
    {"source": "fixture_ada", "id": "ada", "role": "teacher"}
  ],
  "problems": [
    {
      "source": 101,
      "id": "print-seven",
      "revision": "r1",
      "publish": true,
      "catalog": true,
      "cases": [{"input": "input.txt", "expected": "expected.txt"}]
    }
  ]
}
```

将清单保存为 `activation.json`，将题目的真实测试数据放在同一目录。每个版本需要 1–256 组测试。输入和预期输出均为最多 16 MiB 的 UTF-8 文件，禁止 NUL 字节，保留文件中的换行。每个版本的输入和预期输出合计最多 128 MiB。默认只允许激活源标志为公开的题目。若有权释放原隐藏题，在对应条目显式加入 `"allow_hidden": true`。归档必须含有该题的非空题面。导入后的题面仍可从归档读取，可通过 `catalog: true` 将题面发布到公开目录。激活版本采用统一时限。需要按语言调整时，教师应另发采用 `language_v1` 的版本，并核对固定版本的作业和比赛。

```sh
python3 scripts/uoj_activate.py /path/to/activation.json
```

CLI 创建禁用账号，密码哈希为空。源账号分组只保留在归档中，目标身份必须指定为 `student` 或 `teacher`。通过受信任的账号管理入口调用 `Store::reset_account_password` 设置新密码，再调用 `Store::set_account_enabled` 启用账号。

激活、题目版本和映射在同一个事务内写入。`codenexus_uoj_history.activation` 记录源实例、源键、在线 ID 或版本及激活配置。同一清单和题包重跑时保留账号当前的密码及启用状态。单个源账号只能在同一归档实例映射到一个在线账号。同一源题可在其在线题目 ID 下加入新版本。目标冲突、缺少题包或授权、目标映射缺失及版本内容变更会拒绝整批激活。源提交、源成绩、比赛和考生仍供历史查询。

### 在线端到端回归

准备加载了两份 fixture 的临时 MariaDB 源库、一个空 PostgreSQL 测试库及[原生 Python 判题节点](native-judge.md)。配置 `UOJ_MYSQL_COMMAND` 和 `UOJ_PSQL_COMMAND`，并将 `CODENEXUS_TEST_DATABASE_URL` 指向与 `UOJ_PSQL_COMMAND` 相同的 PostgreSQL 测试库。该测试夹具会读取 `CODENEXUS_PYTHON_IMAGE`，可用 `scripts/verify_core.py --only uoj_activation` 自动设置并管理临时测试库。

```sh
cargo test --test uoj_activation -- --ignored --nocapture
```

测试会初始化在线表、归档并对账、从两行文件发布可评测版本、重设密码并启用账号，随后用正式提交入口和一次实际 worker 运行验证 AC。它还检查同批重跑保留账号密码及已有会话，历史 AC 不计入在线通过数，并在判题后重新对账。测试会在专用测试库留下数据。复跑时使用新的空库。

## 后端读取历史

`catalog: true` 将选定版本的题面发布到公开目录。导入优先取 Markdown，原站仅有 HTML 时按文本交给后端展示。难度从待评定开始，隐藏用例不生成公开样例。旧清单省略此字段时只激活判题版本。

`Store::legacy_history` 按会话、来源实例及倒序源提交号分页。只投影已映射账号、当前仍公开的映射题目、源题和提交均公开且无比赛关联的记录。返回源日期、语言、状态和源分数。隐藏题及未映射的历史保留在归档。

仅在迁移人员核实旧提交的公开练习归属和 AC 判定后，才把源提交号列入激活清单的 `confirmed_public_ac`。例如合成 fixture 的 `[302, 303]` 计为一道公开题。脚本还要求源状态为 `Judged`、源分数为 100，任何一项不符都会回滚整批确认。普通历史分数默认只供查询。
