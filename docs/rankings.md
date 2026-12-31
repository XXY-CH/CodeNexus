# 全站排行榜与比赛 Ranking

CodeNexus 提供两套完全隔离的公开排名体系：**公开练习榜（按题目难度分级加分）**与**比赛 Ranking（独立 Elo / Codeforces 风格赛后 Rating）**。两套榜单共用同一套隐私昵称 opt-in 偏好设置。

时限策略只影响每次提交的判定。公开练习按最终有效 AC 计分，比赛按赛制结算，语言倍率不会再乘到积分上。普通重判沿用评测版本，批量校正使用目标版本的策略。[重判规则](judge-operations.md)

## 1. 公开练习榜（`GET /v2/rankings/practice`）

游客可通过 Web 服务的 `GET /v2/rankings/practice` 浏览刷题榜。每行含名次 `rank`、公开昵称 `display_name`、练习总积分 `score` 和公开通过题数 `solved`。账号默认隐藏，停用账号与零解题账号也不会上榜。

公开目录中的 8 档题目难度对应分级加分（每道公开题去重计一次）：

- `unrated`（待评定）：`0` 分
- `introductory`（入门）：`1` 分
- `basic`（基础）：`2` 分
- `intermediate`（进阶）：`5` 分
- `advanced`（提高）：`10` 分
- `challenge`（挑战）：`20` 分
- `elite`（竞赛精英）：`35` 分
- `extreme`（极难）：`50` 分

用户 6 档练习成长等级（起步 / 勤练 / 熟练 / 能手 / 高手 / 资深）同步按练习积分划分为 `0 / 20 / 100 / 300 / 800 / 2000+` 分。

榜单按当前公开目录中的题目 ID 去重。参加计数的证据包括正式公开练习的当前 AC 和明确确认的历史公开 AC，二者通过同一题只计一次。班级、比赛、样例运行、部分分及未经明确确认的历史记录均不计入。

按 `score` 降序、同分按 `solved` 降序排名；`score` 与 `solved` 均相同时共享名次，下一名随占用名次数顺延。并列时按昵称的 UTF-8 字节顺序显示，重名由服务内部稳定排序。分页参数为 `offset`（默认 0）和 `limit`（默认 20，范围 1 至 100）。

## 2. 比赛 Ranking（`GET /v2/rankings/contests` & `GET /v2/me/contest-ratings`）

比赛 Ranking 独立于公开练习分，采用多人 Elo / Codeforces 风格赛后 Rating 算法（初始 `1500`，下限 `100`）：

- 仅对**已结束且已解榜（或无封榜）**、且有效参赛人数 `>= 2` 的正式比赛按结束时间顺序结算。
- 赛后重判或解榜引发 `standings_revision` 变化时，自动按完整时间序确定性重算并落库。
- `GET /v2/rankings/contests` 返回 `{ entries: [{ rank, display_name, rating, max_rating, contests_rated, last_delta }], next_offset }`，按 `rating` 降序排名，同 Rating 共享名次。
- `GET /v2/me/contest-ratings`（需登录）返回本人当前 `rating`、`max_rating`、`contests_rated`、`last_delta`、`tier` 以及逐场赛后变动历史 `history`，不受是否公开上榜影响。

## 3. 昵称隐私偏好（`/v2/me/ranking-preferences`）

登录后使用 `GET /v2/me/ranking-preferences` 查看自己的设置。使用 `PUT` 写入 `{"display_name":"昵称"}` 加入公开榜单或改名，写入 `{"display_name":null}` 退出公开榜单。昵称会公开展示，可以重名。保存时移除首尾空白，保留的内容须为 1 至 128 个 UTF-8 字节且无控制字符。接口接受 Bearer 令牌或浏览器会话。使用浏览器会话写入时需提供同源 `Origin`。

响应均使用 `Cache-Control: no-store`。从仓库根目录运行 `cargo build --release --locked --bin codenexus-init --bin codenexus-status --bin codenexus-web`，再运行 `python3 scripts/verify_rankings_http.py` 可使用隔离的 PostgreSQL 和 Web 服务验收。
