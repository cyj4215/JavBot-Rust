
"use strict";

const screens = {
  "home": {
    "label": "主菜单",
    "group": "入口",
    "tag": "〔 主菜单 〕",
    "title": "主菜单",
    "desc": "主菜单收敛为 2×2 四个模块入口：搜索女优、发现、收藏、设置。每个入口只带自己的动作，不再把全部功能摊在首屏。",
    "points": [
      "搜索女优保持最短路径；搜索历史留在搜索页。",
      "发现页只放热门榜与新人榜；收藏页聚合我的收藏、收藏新作、系列订阅与导出。",
      "设置页收纳语言、推送、使用统计与帮助；旧 nav: 与 hub: 回调仍可落到对应页面。"
    ],
    "message": "<code>〔 主菜单 〕</code>\n\n<b>JavBot</b>\n<i>欢迎回来。女优资料、作品、磁力与收藏，都在这里。</i>\n\n发送女优名开始查询；磁力在作品卡片里。",
    "buttons": [
      [
        {
          "label": "搜索女优",
          "go": "search"
        },
        {
          "label": "发现",
          "go": "discover"
        }
      ],
      [
        {
          "label": "收藏",
          "go": "collection"
        },
        {
          "label": "设置",
          "go": "settings"
        }
      ]
    ]
  },
  "search": {
    "label": "搜索女优",
    "group": "入口",
    "tag": "〔 搜索 〕",
    "title": "搜索女优",
    "desc": "搜索页只保留开始查询需要的例子、搜索历史与主菜单；独立磁力搜索已移除，提示明确告诉用户磁力去哪里找。",
    "points": [
      "示例同时覆盖中文、日文与英文写法。",
      "搜索历史留在搜索页，不再占主菜单一行。",
      "磁力入口写在提示里：打开作品卡片上的「磁力 番号」。"
    ],
    "message": "<code>〔 搜索 〕</code>\n\n<b>搜索女优</b>\n\n发送女优名字进行查询，例如：\n三上悠亚\n明日花キララ\nYua Mikami\n\n<i>磁力：打开女优的「最新作品」或新作推送，在作品卡片上点「磁力 番号」。</i>",
    "buttons": [
      [
        {
          "label": "搜索历史",
          "go": "history"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "discover": {
    "label": "发现",
    "group": "入口",
    "tag": "〔 发现 〕",
    "title": "发现",
    "desc": "发现页只做两件事：看谁最热、看谁刚出道。榜单可按序号回复，也能在页内切到另一张榜。",
    "points": [
      "热门榜默认附带头像照片卡，并带「查看资料」按钮。",
      "新人榜样例展示出道日与作品数，并支持头像卡。",
      "榜单底部的跨榜按钮让两张榜互相到达，不必退回主菜单。"
    ],
    "message": "<code>〔 发现 〕</code>\n\n<b>发现</b>\n\n看看最近谁最热、谁刚出道。榜单按序号回复即可查看资料。",
    "buttons": [
      [
        {
          "label": "热门榜",
          "go": "rank"
        },
        {
          "label": "新人榜",
          "go": "rookie"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "collection": {
    "label": "收藏",
    "group": "入口",
    "tag": "〔 收藏 〕",
    "title": "收藏",
    "desc": "收藏页聚合与收藏有关的所有动作：我的收藏、收藏新作、系列订阅、导出收藏。导出不再和偏好设置混在一起。",
    "points": [
      "我的收藏 / 收藏新作在第一行，常用且对等。",
      "系列订阅 / 导出收藏在第二行，均为收藏的动作。",
      "空收藏、空订阅等状态都仍能回到主菜单。"
    ],
    "message": "<code>〔 收藏 〕</code>\n\n<b>收藏</b>\n\n收藏的女优、她们的新作、订阅的系列和导出，都在这里。",
    "buttons": [
      [
        {
          "label": "我的收藏",
          "go": "favorites"
        },
        {
          "label": "收藏新作",
          "go": "favlatest"
        }
      ],
      [
        {
          "label": "系列订阅",
          "go": "series"
        },
        {
          "label": "导出收藏",
          "toast": "预览：真实 Bot 会发送 favorites_<user>.json 文件。"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "magnetRetired": {
    "label": "磁力引导",
    "group": "设置与帮助",
    "tag": "〔 磁力 〕",
    "title": "磁力引导卡",
    "desc": "独立磁力搜索不再开放。旧入口 /search、/magnet、/m 与直接发番号都会落到这张引导卡，而不是报错；作品上下文里的磁力按钮保持原样。",
    "points": [
      "主菜单、帮助、启动消息与命令目录不再出现搜索磁力。",
      "作品详情、作品列表、新作推送里的「磁力 番号」按钮保持不变。",
      "旧消息按钮给出下一步，不把用户留在死路；作品卡片上的 act:magnet / act:copymagnet 保持有效。"
    ],
    "message": "<code>〔 磁力 〕</code>\n\n<b>磁力搜索已移到作品卡片</b>\n\n现在不单独开放磁力搜索。\n\n先查询女优，打开「最新作品」或查看新作推送，在作品卡片上点「磁力 番号」即可查看磁力链接。",
    "buttons": [
      [
        {
          "label": "搜索女优",
          "go": "search"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "profile": {
    "label": "女优档案",
    "group": "查询与内容",
    "tag": "〔 女优档案 〕",
    "title": "女优档案",
    "desc": "资料按简介、基本资料、身材、履历、作品、更多、别名、相关链接与社媒读取；社媒以「平台 + 可见 handle」直接写在正文，不再只藏在按钮后。",
    "points": [
      "社媒账号直接可读、可点，不只是一排平台名按钮。",
      "字段使用粗体行内标签，替代旧版 emoji 字段图标。",
      "收藏与最新作品在主操作行；资料超长时自动回退为文本卡。"
    ],
    "message": "<code>〔 女优档案 〕</code>\n<b>三上悠亜</b>\n<b>演员ID</b>  <code>SSIS-123</code>\n\n<b>简介</b>\n<blockquote>2015 年にデビュー。映画や舞台でも活動し、幅広い層に支持されている。</blockquote>\n\n<b>基本资料</b>\n<b>年龄</b>  33 岁 · 1993-08-19\n<b>出生地</b>  愛知県\n<b>血型</b>  A\n\n<b>身材</b>\n<b>身高</b>  159\n<b>三围</b>  85 - 58 - 88\n<b>罩杯</b>  G\n\n<b>履历</b>\n<b>职业</b>  女優\n<b>事务所</b>  エイトマン\n<b>出道</b>  2015年\n<b>活跃</b>  2015年—\n\n<b>作品</b>\n<b>作品</b>  共 126 部\n<b>最新作品</b>  最新作のタイトル · 2026-12-01\n\n<b>更多</b>\n<b>兴趣</b>  映画鑑賞\n\n<b>别名</b>\n<b>其他名字</b>  Yua Mikami\n\n<b>相关链接</b>\n<a href=\"#\">Wikipedia · 三上悠亜</a> · <a href=\"#\">JavDb 作品目录</a>\n\n<b>社媒</b>\n<a href=\"#\">X · @yua_mikami</a> · <a href=\"#\">Instagram · @yua_mikami</a>\n\n<i>数据来源：JavBus / JavDb / Wikipedia</i>\n<i>查询时间：2026-12-22 17:29</i>",
    "buttons": [
      [
        {
          "label": "收藏",
          "toast": "预览：点击后会变为「已收藏」，并更新资料卡。"
        },
        {
          "label": "最新作品",
          "go": "works"
        }
      ],
      [
        {
          "label": "← 返回",
          "go": "favorites"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "works": {
    "label": "作品列表",
    "group": "查询与内容",
    "tag": "〔 作品 〕",
    "title": "作品列表",
    "photo": {
      "mark": "示例封面",
      "code": "SSIS"
    },
    "desc": "作品卡以封面为主，文案只保留演员、页码、标题、番号与发售日期；磁力按钮围绕当前作品组织，不再有独立磁力搜索页。",
    "points": [
      "照片 caption 超长时会回退为文本，避免触碰 1024 字符上限。",
      "翻页、详情、磁力排在同一行，来源链接单独一行。",
      "作品详情会显示系列名，并保留订阅本系列的上下文按钮。"
    ],
    "message": "<code>〔 作品 〕</code>\n<b>三上悠亜</b>\n<i>第 1/10 页</i>\n<b>New Release Title</b>\n\n<b>番号</b>  <code>SSIS-123</code>\n<b>发售</b>  2026-12-20",
    "buttons": [
      [
        {
          "label": "详情",
          "toast": "预览：打开作品详情卡，正文含系列名。"
        },
        {
          "label": "磁力",
          "go": "magnets"
        },
        {
          "label": "下一页 →",
          "toast": "预览：这是示例页的最后一页。"
        }
      ],
      [
        {
          "label": "在浏览器查看",
          "toast": "预览：真实 Bot 会在 Telegram 内打开来源页面。"
        }
      ],
      [
        {
          "label": "← 返回",
          "go": "profile"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "magnets": {
    "label": "磁力结果",
    "group": "查询与内容",
    "tag": "〔 磁力 〕",
    "title": "磁力结果",
    "desc": "磁力只从作品卡片/新作推送进入。结果先给作品信息，再给 01 编号条目；大小、字幕、做种数与磁力链接排成可扫读的窄列。",
    "points": [
      "结果页保留返回与主菜单，不再作为独立搜索入口。",
      "磁力链接继续使用 code，Telegram 中点按即可复制。",
      "每条结果最多展示 5 条，来源在底部统一标注。"
    ],
    "message": "<code>〔 磁力 〕</code>\n<b>SSIS-123</b>\n\n<blockquote><b>作品信息</b>\n<b>番号</b>  <code>SSIS-123</code>\n<b>标题</b>  New Release Title\n<b>日期</b>  2026-12-20</blockquote>\n\n<code>01</code>  <b>SSIS-123 1080p 中字</b>\n2.1 GB · 中字 · 做种 42\n<code>magnet:?xt=urn:btih:AAAA</code>\n\n<code>02</code>  <b>SSIS-123 720p</b>\n1.2 GB · 做种 7\n<code>magnet:?xt=urn:btih:BBBB</code>\n\n数据来源：javbus + sukebei",
    "buttons": [
      [
        {
          "label": "在 JavBus 查看",
          "toast": "预览：真实 Bot 会在 Telegram 内打开 JavBus 作品页。"
        }
      ],
      [
        {
          "label": "← 返回",
          "go": "works"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "history": {
    "label": "搜索历史",
    "group": "查询与内容",
    "tag": "〔 搜索历史 〕",
    "title": "搜索历史",
    "desc": "搜索历史只保留女优查询；旧的番号磁力记录不再写入，进入历史页时也会被过滤，按钮只重新查询女优资料。",
    "points": [
      "记录以两位数编号排列，时间用斜体放在右侧。",
      "按钮只保留关键词，不再带 emoji 放大镜。",
      "空历史会直接提供搜索入口。"
    ],
    "message": "<code>〔 搜索历史 〕</code>\n<i>共 12 条记录</i>\n\n<b>01</b>  <b>三上悠亜</b>  <i>2026-12-22 16:20</i>\n<b>02</b>  <b>河北彩花</b>  <i>2026-12-22 15:42</i>\n<b>03</b>  <b>明日花キララ</b>  <i>2026-12-21 19:04</i>\n<b>04</b>  <b>深田えいみ</b>  <i>2026-12-21 18:10</i>\n\n第 1/3 页\n\n<i>点按下方关键词重新查询</i>",
    "buttons": [
      [
        {
          "label": "三上悠亜",
          "go": "profile"
        }
      ],
      [
        {
          "label": "河北彩花",
          "go": "profile"
        }
      ],
      [
        {
          "label": "明日花キララ",
          "go": "profile"
        }
      ],
      [
        {
          "label": "深田えいみ",
          "go": "profile"
        }
      ],
      [
        {
          "label": "下一页 →",
          "toast": "预览：查看下一页历史记录。"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "rank": {
    "label": "热门榜",
    "group": "发现与收藏",
    "tag": "〔 热门榜 〕",
    "title": "热门榜",
    "desc": "热门榜保留编号、名称、回复序号与翻页；默认再发送最多 3 张头像照片卡，每张带「查看资料」按钮；列表下方可切到新人榜。",
    "points": [
      "头像照片卡默认开启（RANK_FEATURE_AVATARS=1，最多 3 张）。",
      "照片按钮用签名回调打开资料，并保留返回当前榜单页。",
      "跨榜按钮与主菜单始终在底部，群聊回复序号的提示保留。"
    ],
    "message": "<code>〔 热门榜 〕</code>\n<i>来源：JavDb 排行榜 · 第 1 页</i>\n\n<b>01</b>  <code>三上悠亜</code>\n<b>02</b>  <code>河北彩花</code>\n<b>03</b>  <code>石原希望</code>\n<b>04</b>  <code>深田えいみ</code>\n<b>05</b>  <code>桃乃木かな</code>\n\n回复序号可查看资料（群聊请回复榜单消息）",
    "buttons": [
      [
        {
          "label": "下一页 →",
          "toast": "预览：翻页后会重新发送本页头像卡。"
        }
      ],
      [
        {
          "label": "新人榜",
          "go": "rookie"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ],
    "extras": [
      {
        "photo": {
          "avatar": true,
          "mark": "#01",
          "code": "三上悠亜"
        },
        "message": "<b>#01</b>  <b>三上悠亜</b>",
        "buttons": [
          [
            {
              "label": "查看资料",
              "toast": "预览：真实 Bot 会打开资料卡，并在底部给出返回榜单的按钮。"
            }
          ]
        ]
      },
      {
        "photo": {
          "avatar": true,
          "mark": "#02",
          "code": "河北彩花"
        },
        "message": "<b>#02</b>  <b>河北彩花</b>",
        "buttons": [
          [
            {
              "label": "查看资料",
              "toast": "预览：真实 Bot 会打开资料卡，并在底部给出返回榜单的按钮。"
            }
          ]
        ]
      },
      {
        "photo": {
          "avatar": true,
          "mark": "#03",
          "code": "石原希望"
        },
        "message": "<b>#03</b>  <b>石原希望</b>",
        "buttons": [
          [
            {
              "label": "查看资料",
              "toast": "预览：真实 Bot 会打开资料卡，并在底部给出返回榜单的按钮。"
            }
          ]
        ]
      }
    ]
  },
  "rookie": {
    "label": "新人榜",
    "group": "发现与收藏",
    "tag": "〔 新人榜 〕",
    "title": "新人榜",
    "desc": "新人榜复用同一套榜单版式，并解析 joyu-data 的头像、出道日与作品数；有头像的条目会附带头像照片卡。",
    "points": [
      "每条新人下面增加「出道日 · 作品数」斜体元数据。",
      "有头像的条目发送照片卡，同样带「查看资料」按钮。",
      "底部可切到热门榜与主菜单，翻页规则与热门榜一致。"
    ],
    "message": "<code>〔 新人榜 〕</code>\n<i>来源：AV女優データ帳 · 第 1 页</i>\n\n<b>01</b>  <b>斉藤かさね</b>\n<i>12-30 出道 · 0 部作品</i>\n<b>02</b>  <b>木下冴子</b>\n<i>12-05 出道 · 1 部作品</i>\n<b>03</b>  <b>桜井礼子</b>\n<i>12-05 出道 · 1 部作品</i>\n<b>04</b>  <b>古矢可央理</b>\n<i>12-05 出道 · 1 部作品</i>\n<b>05</b>  <b>バービー・ビーチ</b>\n<i>12-05 出道 · 1 部作品</i>\n<b>06</b>  <b>小鳥遊なぎ</b>\n<i>12-05 出道 · 1 部作品</i>",
    "buttons": [
      [
        {
          "label": "下一页 →",
          "toast": "预览：进入新人榜下一页。"
        }
      ],
      [
        {
          "label": "热门榜",
          "go": "rank"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ],
    "extras": [
      {
        "photo": {
          "avatar": true,
          "mark": "#05",
          "code": "バービー・ビーチ"
        },
        "message": "<b>#05</b>  <b>バービー・ビーチ</b>\n<i>12-05 出道 · 1 部作品</i>",
        "buttons": [
          [
            {
              "label": "查看资料",
              "toast": "预览：真实 Bot 会打开资料卡。"
            }
          ]
        ]
      },
      {
        "photo": {
          "avatar": true,
          "mark": "#06",
          "code": "小鳥遊なぎ"
        },
        "message": "<b>#06</b>  <b>小鳥遊なぎ</b>\n<i>12-05 出道 · 1 部作品</i>",
        "buttons": [
          [
            {
              "label": "查看资料",
              "toast": "预览：真实 Bot 会打开资料卡。"
            }
          ]
        ]
      }
    ]
  },
  "push": {
    "label": "新作推送",
    "group": "发现与收藏",
    "tag": "〔 新作上架 〕",
    "title": "新作推送",
    "desc": "通知先给演员、番号与引用块标题，再给日期与磁力；按钮短而明确，围绕当前作品。磁力入口只围绕当前作品，不再有独立搜索。",
    "points": [
      "“新作上架”货架标签替代旧版的长通知标题。",
      "磁力链接放在可复制的 code 文本里。",
      "详情按钮只在链接有效时出现，避免无效按钮。"
    ],
    "message": "<code>〔 新作上架 〕</code>\n<b>三上悠亜</b>\n<b><code>SSIS-123</code></b>\n<blockquote>New Release Title</blockquote>\n<i>2026-12-20</i>\n\n<b>磁力链接 · 点按复制</b>\n<code>magnet:?xt=urn:btih:ABCDEF123456</code>",
    "buttons": [
      [
        {
          "label": "查询 三上悠亜",
          "go": "profile"
        },
        {
          "label": "查看详情",
          "toast": "预览：真实 Bot 会在 Telegram 内打开详情链接。"
        }
      ],
      [
        {
          "label": "磁力 SSIS-123",
          "go": "magnets"
        }
      ]
    ]
  },
  "favorites": {
    "label": "我的收藏",
    "group": "发现与收藏",
    "tag": "〔 收藏 〕",
    "title": "我的收藏",
    "photo": {
      "mark": "示例封面",
      "code": "SSIS"
    },
    "desc": "收藏卡把人物、状态徽标、关键数据、作品数、相关链接、社媒与操作分开；社媒与相关链接直接写在正文，不再做成链接按钮，取消收藏单独放在最后一行。",
    "points": [
      "社媒以「平台 + 可见 handle」直接展示，不只是一排平台按钮。",
      "昵称、事务所、兴趣等个人信息在可得时紧凑补充。",
      "链接按钮行移除后，键盘只留当前收藏需要的动作。"
    ],
    "message": "<code>〔 收藏 〕</code>  <i>1 / 12</i>\n<b>三上悠亜</b>\n<code>〔 2 天前有新作 〕</code>\n<i>Yua Mikami</i>\n<b>昵称</b>  Yua · <b>事务所</b>  エイトマン · <b>兴趣</b>  映画鑑賞\n<b>生日</b>  1993-08-19 · 33 岁 · <b>身高</b>  159 cm · <b>罩杯</b>  G · <b>出生地</b>  愛知県\n<b>三围</b>  85 - 58 - 88 cm · <b>血型</b>  A\n<b>出道</b>  2015 · <b>活跃</b>  2015—\n<b>作品</b>  126 部 · <b>最新</b>  SSIS-999 · 12-20\n\n<b>相关链接</b>\n<a href=\"#\">Wikipedia · 三上悠亜</a> · <a href=\"#\">JavDb 作品目录</a>\n\n<b>社媒</b>\n<a href=\"#\">X · @yua_mikami</a> · <a href=\"#\">Instagram · @yua_mikami</a>\n收藏于 2026-11-02 · 最近查询 2026-12-22",
    "buttons": [
      [
        {
          "label": "资料",
          "go": "profile"
        },
        {
          "label": "作品",
          "go": "works"
        },
        {
          "label": "→",
          "toast": "预览：切换到下一张收藏卡。"
        }
      ],
      [
        {
          "label": "排序 · 收藏时间",
          "toast": "预览：下一次点击会切换为「名称」排序。"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ],
      [
        {
          "label": "取消收藏",
          "toast": "预览：取消成功后会出现「撤销」按钮。"
        }
      ]
    ]
  },
  "favlatest": {
    "label": "收藏新作",
    "group": "发现与收藏",
    "tag": "〔 收藏新作 〕",
    "title": "收藏新作",
    "desc": "收藏女优新作默认以封面相册发送；发完作品后追加带返回按钮的页脚。空结果与失败状态也都有重试、返回收藏与主菜单。",
    "points": [
      "作品相册由 Telegram 原生媒体承载，无法在相册上挂键盘。",
      "页脚提供重新查询、返回收藏与主菜单，不再是无路的尽头。",
      "无封面时回退为文本摘要，页脚导航仍然保留。"
    ],
    "leading": [
      {
        "photo": {
          "mark": "示例封面",
          "code": "SSIS"
        },
        "message": "<code>〔 作品 〕</code>\n<b>三上悠亜</b>\n<b>New Release Title</b>\n\n<b>番号</b>  <code>SSIS-999</code>\n<b>发售</b>  2026-12-20"
      },
      {
        "photo": {
          "mark": "示例封面",
          "code": "SSIS"
        },
        "message": "<code>〔 作品 〕</code>\n<b>河北彩花</b>\n<b>Another Release</b>\n\n<b>番号</b>  <code>SSIS-888</code>\n<b>发售</b>  2026-12-18"
      }
    ],
    "message": "<code>〔 收藏新作 〕</code>\n\n以上是收藏女优的最新作品，共 2 部。",
    "buttons": [
      [
        {
          "label": "重新查询",
          "toast": "预览：重新拉取收藏女优的最新作品。"
        },
        {
          "label": "← 收藏",
          "go": "collection"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "series": {
    "label": "系列订阅",
    "group": "发现与收藏",
    "tag": "〔 系列订阅 〕",
    "title": "系列订阅",
    "desc": "系列订阅不再靠盲猜。我的订阅页只列已订阅系列与取消按钮，并给出「发现更多系列」入口；选项来自 JavDb 公开目录。",
    "points": [
      "按钮带名字，避免在多个订阅之间误删。",
      "「发现更多系列」进入公开目录；每页 6 项，命中已订阅条目会标记。",
      "旧 JavBus 订阅保留原有 ID；新订阅以 javdb: 前缀保存并由 JavDb 检查新作。"
    ],
    "message": "<code>〔 系列订阅 〕</code>\n<b>系列订阅</b>\n<i>2 个订阅</i>\n\n<b>01</b>  <b>AIリマスター版</b>\n<b>02</b>  <b>【初撮り】ネットでAV応募→AV体験撮影</b>\n\n点按下方按钮取消订阅：",
    "buttons": [
      [
        {
          "label": "取消订阅 · AIリマスター版",
          "toast": "预览：取消后列表会原地刷新。"
        }
      ],
      [
        {
          "label": "取消订阅 · 【初撮り】ネットでAV応募→AV体験撮影",
          "toast": "预览：取消后列表会原地刷新。"
        }
      ],
      [
        {
          "label": "发现更多系列",
          "go": "seriesDiscover"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "seriesDiscover": {
    "label": "发现系列",
    "group": "发现与收藏",
    "tag": "〔 系列订阅 〕",
    "title": "发现系列",
    "desc": "发现系列页把 JavDb 公开目录变成可选项：每页 6 项连续窗口，列出完整系列名、作品数与已订阅标记，点按按钮即可订阅。",
    "points": [
      "不登录任何站点，也不要求用户输入系列 ID。",
      "已订阅条目以「已订阅」标出，不重复给订阅按钮；取消订阅仍在「我的订阅」。",
      "页码按连续 6 项窗口推进，JavDb 每页 60 项都会走到。"
    ],
    "message": "<code>〔 系列订阅 〕</code>\n<b>发现系列</b>\n<i>来源：JavDb 系列目录 · 第 1 页</i>\n\n不登录任何站点。点按下方按钮订阅；系列新作会按你的推送设置送达。\n\n<b>01</b>  <b>【初撮り】ネットでAV応募→AV体験撮影</b>  <i>1172 部作品</i>  <code>〔 已订阅 〕</code>\n<b>02</b>  <b>AIリマスター版</b>  <i>813 部作品</i>  <code>〔 已订阅 〕</code>\n<b>03</b>  <b>VR BEST</b>  <i>787 部作品</i>\n<b>04</b>  <b>マジ軟派、初撮。</b>  <i>782 部作品</i>\n<b>05</b>  <b>トコダケ</b>  <i>780 部作品</i>\n<b>06</b>  <b>アドア</b>  <i>774 部作品</i>",
    "buttons": [
      [
        {
          "label": "订阅系列 · VR BEST",
          "toast": "预览：已订阅 VR BEST，新作会按推送设置送达。"
        }
      ],
      [
        {
          "label": "订阅系列 · マジ軟派、初撮。",
          "toast": "预览：已订阅，本页会原地刷新并标为已订阅。"
        }
      ],
      [
        {
          "label": "订阅系列 · トコダケ",
          "toast": "预览：已订阅，本页会原地刷新并标为已订阅。"
        }
      ],
      [
        {
          "label": "订阅系列 · アドア",
          "toast": "预览：已订阅，本页会原地刷新并标为已订阅。"
        }
      ],
      [
        {
          "label": "下一页 →",
          "toast": "预览：继续查看接下来的 6 个系列。"
        }
      ],
      [
        {
          "label": "我的订阅",
          "go": "series"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "digest": {
    "label": "每日汇总",
    "group": "通知与报告",
    "tag": "〔 每日汇总 〕",
    "title": "每日汇总",
    "desc": "每日汇总是新作索引：先给日期、女优/系列数与作品总数，再按 01 编号分组列出作品；不再直接贴原始磁力串，磁力交给两列按钮。",
    "points": [
      "即时通知仍保留可复制的原始磁力链接；每日汇总只做索引，避免一屏磁力墙。",
      "收藏女优与系列订阅的新作都会进入同一张汇总（修复了汇总模式下系列新作不送达的问题）。",
      "底部固定「收藏」与「主菜单」；系列分组标为「系列 · 名称」。"
    ],
    "message": "<code>〔 每日汇总 〕</code>\n<b>今日新作 · 5 部</b>\n<i>2026-12-22 · 2 位女优 · 1 个系列</i>\n\n<b>01</b>  <b>三上悠亜</b>\n<code>SSIS-999</code>  <i>2026-12-20</i>  New Release Title\n<code>SSIS-998</code>  <i>2026-12-18</i>  Another Release\n\n<b>02</b>  <b>河北彩花</b>\n<code>SSIS-888</code>  <i>2026-12-19</i>  Second Release\n\n<b>03</b>  <b>系列 · 【初撮り】ネットでAV応募→AV体験撮影</b>\n<code>SIRO-5795</code>  <i>2026-12-20</i>  Debut Story\n<code>SIRO-5794</code>  <i>2026-12-18</i>  Another Story\n\n<i>点按下方「磁力 番号」查看链接。</i>",
    "buttons": [
      [
        {
          "label": "磁力 SSIS-999",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        },
        {
          "label": "磁力 SSIS-998",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        }
      ],
      [
        {
          "label": "磁力 SSIS-888",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        },
        {
          "label": "磁力 SIRO-5795",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        }
      ],
      [
        {
          "label": "磁力 SIRO-5794",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        }
      ],
      [
        {
          "label": "收藏",
          "go": "collection"
        },
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "report": {
    "label": "3 日收藏报告",
    "group": "通知与报告",
    "tag": "〔 收藏报告 〕",
    "title": "3 日收藏报告",
    "desc": "每 3 天发给开启推送且有收藏的用户：先报近 3 日新作（最多 8 部），再点名其余暂无新作的收藏；所有文本按上限裁剪，消息保持短而完整，并给出收藏新作 / 我的收藏 / 主菜单。",
    "points": [
      "统计窗口为发送日往前 3 天（含发送日，12-19 → 12-22），避免周期边界漏报。",
      "新作优先：01 编号按女优分组，每部作品给出番号、日期、标题与磁力状态；省略的会注明数量。",
      "没有新作时不是空白：显示最近作品兜底、其余收藏名单与直接下一步。"
    ],
    "message": "<code>〔 收藏报告 〕</code>\n<b>3 日收藏报告</b>\n<i>12-19 → 12-22 · 收藏 8 位</i>\n\n<b>本期新作</b>  <i>3 部新作 · 2 位女优</i>\n\n<b>01</b>  <b>三上悠亜</b>\n<code>SSIS-999</code>  <i>2026-12-20</i>  New Release Title\n<i>磁力 3 个</i>\n<code>SSIS-997</code>  <i>2026-12-19</i>  Another Release\n<i>磁力待补</i>\n\n<b>02</b>  <b>河北彩花</b>\n<code>SSIS-888</code>  <i>2026-12-21</i>  Second Release\n<i>磁力 2 个</i>\n\n<b>其余 6 位收藏</b>  <i>暂无新作</i>\n本郷愛 · 七沢みあ · 東雲みれい · 白桃花 · 石原希望 · 深田えいみ",
    "buttons": [
      [
        {
          "label": "磁力 SSIS-999",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        },
        {
          "label": "磁力 SSIS-997",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        }
      ],
      [
        {
          "label": "磁力 SSIS-888",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        }
      ],
      [
        {
          "label": "收藏新作",
          "go": "favlatest"
        },
        {
          "label": "我的收藏",
          "go": "favorites"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "reportQuiet": {
    "label": "报告 · 无新作",
    "group": "通知与报告",
    "tag": "〔 收藏报告 〕",
    "title": "3 日收藏报告 · 无新作",
    "desc": "没有新作的周期也有内容：说明本期无新作，给出收藏里最近的一部作品（带磁力按钮），其余收藏点名，并保留收藏新作 / 我的收藏 / 主菜单。",
    "points": [
      "无新作时不再堆叠「暂无作品」占位；用一句 state 说明 + 最近作品兜底。",
      "同样注明本期检查范围与发送日往前 3 天的窗口。",
      "按钮始终给出下一步，不让周期报告变成死路。"
    ],
    "message": "<code>〔 收藏报告 〕</code>\n<b>3 日收藏报告</b>\n<i>12-19 → 12-22 · 收藏 8 位</i>\n\n<b>本期新作</b>  <i>暂无</i>\n近 3 日没有收藏女优上架新作。\n\n<b>最近作品</b>  三上悠亜\n<code>SSIS-990</code>  <i>2026-12-12</i>  Earlier Release\n<i>磁力 2 个</i>\n\n<b>其余 7 位收藏</b>  <i>暂无新作</i>\n本郷愛 · 七沢みあ · 東雲みれい · 白桃花 · 石原希望 · 深田えいみ · 河北彩花",
    "buttons": [
      [
        {
          "label": "磁力 SSIS-990",
          "toast": "预览：真实 Bot 会查询该作品的磁力链接。"
        }
      ],
      [
        {
          "label": "收藏新作",
          "go": "favlatest"
        },
        {
          "label": "我的收藏",
          "go": "favorites"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "stats": {
    "label": "使用统计",
    "group": "设置与帮助",
    "tag": "〔 统计 〕",
    "title": "使用统计",
    "desc": "全局统计只有一张窄表：粗体标签加等宽数字，不放图表或多余装饰。",
    "points": [
      "展示后端已有的 5 个累计指标。",
      "数值用 code 呈现，便于跨客户端对齐。",
      "底部保留返回主菜单。"
    ],
    "message": "<code>〔 统计 〕</code>\n<i>所有用户的累计数据</i>\n\n<b>搜索次数</b>  <code>12480</code>\n<b>女优资料浏览</b>  <code>8236</code>\n<b>磁力搜索</b>  <code>9912</code>\n<b>收藏</b>  <code>4210</code>\n<b>取消收藏</b>  <code>965</code>",
    "buttons": [
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "settings": {
    "label": "设置",
    "group": "设置与帮助",
    "tag": "〔 设置 〕",
    "title": "设置",
    "desc": "设置是一张统一的偏好卡：语言、推送、使用统计与帮助；导出收藏已移到收藏页。点按按钮后原地刷新并给 toast 反馈。",
    "points": [
      "当前选项带 ✓，不用再读一行说明文字。",
      "推送模式下面直接解释逐条、每日汇总与 3 日收藏报告的关系。",
      "统计和帮助留在这里；导出收藏不再混入偏好设置。"
    ],
    "message": "<code>〔 设置 〕</code>\n\n<b>语言</b>  中文\n<b>新作推送</b>  逐条推送\n\n逐条：有新作立即通知\n每日汇总：每天合并一条（收藏女优与系列订阅）\n开启任一推送后，每 3 天另发收藏报告\n\n<i>点按下方按钮切换，修改会立即生效。</i>",
    "buttons": [
      [
        {
          "label": "✓ 中文",
          "toast": "预览页只展示中文界面；真实 Bot 会切换到中文。"
        },
        {
          "label": "English",
          "toast": "预览页只展示中文界面；真实 Bot 会切换到 English。"
        },
        {
          "label": "日本語",
          "toast": "预览页只展示中文界面；真实 Bot 会切换到 日本語。"
        }
      ],
      [
        {
          "label": "✓ 逐条推送",
          "toast": "预览：切换后设置卡会原地刷新。"
        },
        {
          "label": "每日汇总",
          "toast": "预览：切换后设置卡会原地刷新。"
        },
        {
          "label": "关闭推送",
          "toast": "预览：切换后设置卡会原地刷新。"
        }
      ],
      [
        {
          "label": "使用统计",
          "go": "stats"
        },
        {
          "label": "帮助",
          "go": "help"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  },
  "help": {
    "label": "帮助",
    "group": "设置与帮助",
    "tag": "〔 帮助 〕",
    "title": "帮助",
    "desc": "帮助页按「查询 / 发现 / 收藏 / 更多」分组列出命令；顶部说明四模块主菜单，底部提示磁力改从作品卡片进入，不再宣传 /search。",
    "points": [
      "不再列出独立磁力搜索命令；/search 等旧入口由引导卡承接。",
      "主菜单和搜索/设置固定在键盘上，帮助不再是第二张主菜单。",
      "旧命令名保持不变，命令目录与帮助文字同步收敛。",
      "补充每日汇总与 3 日收藏报告的分工说明。"
    ],
    "message": "<code>〔 帮助 〕</code>\n<i>主菜单分为「搜索女优」「发现」「收藏」「设置」四块；下面的命令仍可直接使用。</i>\n\n<b>查询</b>\n<code>/s 名字</code>  查询女优资料\n\n<b>发现</b>\n<code>/rank [数量] [页码]</code>  热门女优榜\n<code>/rookie [数量] [页码]</code>  近期出道女优\n\n<b>收藏</b>\n<code>/fav 名字</code>  收藏女优（支持批量）\n<code>/unfav 名字</code>  取消收藏\n<code>/myfav</code>  查看我的收藏\n<code>/favlatest</code>  收藏女优最新作品\n<code>/series</code>  查看、发现与取消系列订阅\n<code>/exportfav</code>  导出收藏为 JSON\n\n<b>更多</b>\n<code>/language</code>  切换语言\n<code>/history</code>  搜索历史\n<code>/push [on|digest|off]</code>  新作推送模式\n<code>/stats</code>  使用统计\n\n<i>每日汇总：每天合并推送收藏女优与系列订阅的新作；3 日收藏报告：每 3 天汇总一次收藏近况。</i>\n<i>直接发送女优名字即可查询；发番号不再单独搜磁力。</i>\n<i>磁力：打开女优的「最新作品」或新作推送，在作品卡片上点「磁力 番号」。</i>",
    "buttons": [
      [
        {
          "label": "搜索女优",
          "go": "search"
        },
        {
          "label": "设置",
          "go": "settings"
        }
      ],
      [
        {
          "label": "主菜单",
          "go": "home"
        }
      ]
    ]
  }
};

const screenGroups = [
  {
    "label": "入口",
    "ids": [
      "home",
      "search",
      "discover",
      "collection"
    ]
  },
  {
    "label": "查询与内容",
    "ids": [
      "profile",
      "works",
      "magnets",
      "history"
    ]
  },
  {
    "label": "发现与收藏",
    "ids": [
      "rank",
      "rookie",
      "push",
      "favorites",
      "favlatest",
      "series",
      "seriesDiscover"
    ]
  },
  {
    "label": "通知与报告",
    "ids": [
      "digest",
      "report",
      "reportQuiet"
    ]
  },
  {
    "label": "设置与帮助",
    "ids": [
      "settings",
      "stats",
      "help",
      "magnetRetired"
    ]
  }
];

const screenOrder = screenGroups.flatMap((group) => group.ids);

const chatEl = document.getElementById("chat");
const navEl = document.getElementById("screen-nav");
const noteTagEl = document.getElementById("note-tag");
const noteTitleEl = document.getElementById("note-title");
const noteDescEl = document.getElementById("note-desc");
const notePointsEl = document.getElementById("note-points");
const currentEl = document.getElementById("stage-current");
const prevBtn = document.getElementById("prev-screen");
const nextBtn = document.getElementById("next-screen");
const toastEl = document.getElementById("toast");
const phoneFrame = document.querySelector(".phone-frame");

let currentScreen = "home";
let toastTimer = null;

function showToast(message) {
  toastEl.textContent = message;
  toastEl.classList.add("is-visible");
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toastEl.classList.remove("is-visible");
  }, 2400);
}

function buildNav() {
  for (const group of screenGroups) {
    const wrapper = document.createElement("div");
    wrapper.className = "screen-nav__group";

    const label = document.createElement("p");
    label.className = "screen-nav__label";
    label.textContent = group.label;
    wrapper.appendChild(label);

    for (const id of group.ids) {
      const screen = screens[id];
      const button = document.createElement("button");
      button.type = "button";
      button.className = "nav-item";
      button.dataset.screen = id;
      button.textContent = screen.label;
      button.addEventListener("click", () => selectScreen(id));
      wrapper.appendChild(button);
    }

    navEl.appendChild(wrapper);
  }
}

function buildPhoto(photo) {
  const el = document.createElement("div");
  el.className = "tg-photo" + (photo.avatar ? " tg-photo--avatar" : "");
  el.setAttribute("aria-label", photo.mark);

  const mark = document.createElement("span");
  mark.className = "tg-photo__mark";
  mark.textContent = photo.mark;
  el.appendChild(mark);

  const code = document.createElement("span");
  code.className = "tg-photo__code";
  code.textContent = photo.code;
  el.appendChild(code);

  return el;
}

function buildKeyboard(rows) {
  const keyboard = document.createElement("div");
  keyboard.className = "tg-keyboard";
  keyboard.setAttribute("aria-label", "内联键盘");

  for (const row of rows) {
    const rowEl = document.createElement("div");
    rowEl.className = "kb-row" + (row.length >= 4 ? " kb-row--dense" : "");
    rowEl.style.gridTemplateColumns = "repeat(" + row.length + ", minmax(0, 1fr))";

    for (const spec of row) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "kb-btn";
      button.textContent = spec.label;
      button.addEventListener("click", () => {
        if (spec.go) {
          selectScreen(spec.go);
        } else if (spec.toast) {
          showToast(spec.toast);
        }
      });
      rowEl.appendChild(button);
    }

    keyboard.appendChild(rowEl);
  }

  return keyboard;
}

function buildEntry(spec, showSender) {
  const entry = document.createElement("div");
  entry.className = "tg-entry" + (showSender ? "" : " tg-entry--cont");

  if (showSender) {
    const sender = document.createElement("div");
    sender.className = "tg-sender";
    sender.textContent = "JavBot";
    entry.appendChild(sender);
  }

  const bubble = document.createElement("div");
  bubble.className = "tg-bubble" + (spec.photo ? " has-photo" : "");

  if (spec.photo) {
    bubble.appendChild(buildPhoto(spec.photo));
    const caption = document.createElement("div");
    caption.className = "tg-caption msg-html";
    caption.innerHTML = spec.message;
    bubble.appendChild(caption);
  } else {
    const content = document.createElement("div");
    content.className = "msg-html";
    content.innerHTML = spec.message;
    bubble.appendChild(content);
  }

  bubble.addEventListener("click", (event) => {
    const link = event.target.closest("a");
    if (link) {
      event.preventDefault();
      showToast("预览：真实 Bot 会在 Telegram 内打开外部链接。");
    }
  });

  entry.appendChild(bubble);

  if (spec.buttons && spec.buttons.length > 0) {
    entry.appendChild(buildKeyboard(spec.buttons));
  }

  return entry;
}

function renderScreen(id) {
  const screen = screens[id];
  chatEl.innerHTML = "";

  const day = document.createElement("div");
  day.className = "tg-day";
  day.textContent = "今天 16:20";
  chatEl.appendChild(day);

  const messages = [];
  if (screen.leading) messages.push(...screen.leading);
  messages.push({ photo: screen.photo, message: screen.message, buttons: screen.buttons });
  if (screen.extras) messages.push(...screen.extras);

  messages.forEach((item, index) => {
    chatEl.appendChild(buildEntry(item, index === 0));
  });

  chatEl.scrollTop = 0;
  phoneFrame.scrollTop = 0;
}

function updateChrome(id) {
  const screen = screens[id];
  noteTagEl.textContent = screen.tag;
  noteTitleEl.textContent = screen.title;
  noteDescEl.textContent = screen.desc;
  currentEl.textContent = screen.label;

  notePointsEl.innerHTML = "";
  for (const point of screen.points) {
    const item = document.createElement("li");
    item.textContent = point;
    notePointsEl.appendChild(item);
  }

  document.querySelectorAll(".nav-item").forEach((item) => {
    const active = item.dataset.screen === id;
    item.setAttribute("aria-current", active ? "true" : "false");
  });

  const index = screenOrder.indexOf(id);
  prevBtn.disabled = index <= 0;
  nextBtn.disabled = index >= screenOrder.length - 1;
}

function selectScreen(id, options = {}) {
  if (!screens[id]) return;
  window.clearTimeout(toastTimer);
  toastEl.classList.remove("is-visible");
  currentScreen = id;
  updateChrome(id);
  renderScreen(id);
  if (!options.silent) {
    history.replaceState(null, "", "#screen=" + encodeURIComponent(id));
  }
}

function moveScreen(step) {
  const index = screenOrder.indexOf(currentScreen);
  const next = screenOrder[index + step];
  if (next) selectScreen(next);
}

buildNav();
prevBtn.addEventListener("click", () => moveScreen(-1));
nextBtn.addEventListener("click", () => moveScreen(1));

const hashScreen = new URLSearchParams(location.hash.replace(/^#/, "")).get("screen");
selectScreen(screens[hashScreen] ? hashScreen : "home", { silent: true });

window.addEventListener("hashchange", () => {
  const id = new URLSearchParams(location.hash.replace(/^#/, "")).get("screen");
  if (screens[id] && id !== currentScreen) selectScreen(id, { silent: true });
});
