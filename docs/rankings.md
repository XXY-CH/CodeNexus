# 全站公开刷题榜

游客可通过 Web 服务的 `GET /v2/rankings/practice` 浏览刷题榜。每行只含名次 `rank`、公开昵称 `display_name` 和通过题数 `solved`。账号默认隐藏，停用账号与零解题账号也不会上榜。

登录后使用 `GET /v2/me/ranking-preferences` 查看自己的设置。使用 `PUT` 写入 `{"display_name":"昵称"}` 加入或改名，写入 `{"display_name":null}` 退出。昵称会公开展示，可以重名。保存时移除首尾空白，保留的内容须为 1 至 128 个 UTF-8 字节且无控制字符。接口接受 Bearer 令牌或浏览器会话。使用浏览器会话写入时需提供同源 `Origin`。

榜单按当前公开目录中的题目 ID 去重。参加计数的证据包括正式公开练习的当前 AC 和明确确认的历史公开 AC，二者通过同一题只计一次。班级、比赛、样例运行、部分分及未经明确确认的历史记录均不计入。

题数降序，同题数共享名次，下一名随占用名次数顺延。并列时按昵称的 UTF-8 字节顺序显示，重名由服务内部稳定排序。分页参数为 `offset`（默认 0）和 `limit`（默认 20，范围 1 至 100）。使用响应中的 `next_offset` 查询下一页，末页为 `null`。

每页使用一次数据库查询读取当前状态。重判、目录上架或下架、昵称设置更新等在事务提交后反映于新请求。分页期间榜单变化时可能出现行移动、重复或跳过，从首页重读可取得更新后的排名。响应使用 `Cache-Control: no-store`。

从仓库根目录运行 `cargo build --release --locked --bin codenexus-init --bin codenexus-status --bin codenexus-web`，再运行 `python3 scripts/verify_rankings_http.py` 可使用隔离的 PostgreSQL 和 Web 服务验收。
