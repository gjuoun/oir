# OIR Panel UI 方案（OIR-196 · t01，docs-only）

- 日期：2026-12-30；基线：repo main e6ab758f，nsh 0.11.1 (9b9260c)
- 输入：ui-redesign 三份调研（agent-1/agent-2/design-proposal）、OIR-196 issue（Jun 原话）
- 本文是 t02（component library 最小绑定清单，§2.2）/ t03（markdown 独立任务，§1 加 §2.4）/ 其后 layout 与 chat 任务的执行依据：决定、实测证据、API 草案、触点清单都在此，不需要回头翻调研稿。未实测项一律标 unverified 并写明在哪个任务烧掉。

## 0. 决定先行

| # | 决定 | 一句话理由 |
|---|---|---|
| D1 | Markdown 用 nsh/base 原生 TextView（markdown prop），t03 只做 ui 封装（Markdown 组件 + classes 映射 + links 拦截过滤 + renderCodeBlock 接 CodeBlock），不引入任何新依赖 | 探针四项门槛全过：web 目标子集渲染带样式、classes 可强制气泡色、links=report 可拦截过滤且不打开、NSH 运行时 parse 探针通过（§1.2 证据 5）。代价是 wasm 体积（§4 第 1 项，待 Jun 确认）|
| D2 | micromark/mdast 栈否决（本轮实测失败，非弃嫌） | nsh check 与 nsh package --target web 都能过，但 NSH 运行时探针报 document is not defined——其传递依赖 decode-named-character-reference 的 browser exports 指向用 document.createElement 的 DOM 实现（§1.2 证据 3） |
| D3 | 子集契约由 TextView 原生覆盖：heading/bold/italic/inline code/code fence/link/list（嵌套与 task）/quote/paragraph/hr 全部原生渲染，另含 table/alerts/footnotes/math；wrapper 只管 tone classes、link 过滤、code 接管与 options 收窄（html/images 关闭） | 覆盖面超过原自研子集且经探针实证（§1.4）；marked lexer 路线存档为备选（证据 2 可用但体积与依赖面不占优），不做 hybrid |
| D4 | 组件层缺口：t02 补 6 件（Icon、Button、Badge、Surface、ContextMenu、Collapsible），Markdown 与 CodeBlock 归 t03（TextView 封装）；Dot/Field 保留原 API | nsh/base 已有原语全部复用（Button/Collapsible/ContextMenu/MenuItem/Sheet/Dialog/Popover/Tooltip 等，§2.1）；缺口全是给原语穿 token 外衣而非造轮子（注：ContextMenu wrapper 已于 t10 删除，见 §3.3） |
| D5 | 布局沿用现状骨架（顶栏 + 五列看板 + 右侧 Sheet 560px），布局任务（t04）只换装与减负：卡片去 cost、顶栏去总 cost、控件文字转 icon（t03 只做 markdown 封装，不做布局减负；归属更正见 §5 对账注记） | 骨架已通过 Jun 验收（OIR-195），agent-2 的五列分桶与状态映射现行有效；本轮痛点是密度与渲染，不是结构（§3） |
| D6 | 面板保持只读观察面：无 composer、无写操作；卡片右键菜单已按 Jun 2026-12-31 反馈删除（t10），左键点卡开 Sheet、子代理导航改 Sheet 内 tab 条（§3.3） | 现状 nsh.json capabilities 只有 loopback GET；任何写菜单项（stop/delete session 等）不在本轮 |

## 1. Markdown 渲染

### 1.1 候选盘点（源码级证据；实测列指是否在 NSH 真跑过）

| 候选 | 版本 | 输出形态 | DOM/eval 依赖（源码） | 传递依赖 | 类型 | 许可证 | NSH 实测 | 结论 |
|---|---|---|---|---|---|---|---|---|
| TextView（nsh/base 原生） | 随 NSH 0.11.1 | 三入口原生渲染：markdown（CommonMark + GitHub：tables、task lists、footnotes、alerts、formulas、HTML）、html、document AST；静态 TextView.parse(markdown) 返回同形态 TextViewDocument；options 支持 streaming；per-part classes/styles；links report/open；renderCodeBlock/renderCustom | Rust 原生实现随运行时 wasm 发布，无 JS DOM/eval 面（NSH 运行时与 web 探针实测，证据 5） | 0（app 侧零新依赖；运行时 wasm 增量见证据 5） | base.d.ts 全套：TextViewProps、TextViewClasses、TextViewDocument、MarkdownOptions 等 | 随 nsh 发行 | 通过：parse 探针（48/48）、web 目标渲染与点击探针全过（§1.2 证据 5） | 采用（D1） |
| marked | 18.4.4 | marked.lexer() 返回 token 树（含 inline 嵌套）；marked.parse() 返回 HTML 字符串 | lib/marked.esm.js 内 document 出现 0 次、eval 0 次（grep 实测）；纯字符串解析 | 0 | 包内 lib/marked.d.ts | MIT | 通过：check / package / 运行时探针全过（§1.2 证据 2） | 备选路线：实测可用且探针可复现（附录），但 TextView 探针全过后不再是首选；仅当 TextView 路线出实测外问题时回退（§1.3） |
| micromark + mdast-util-from-markdown | 4.0.2 / 2.0.3 | mdast 树（最干净的 AST 形态） | 直接依赖无 DOM，但传递依赖 decode-named-character-reference 的 browser 入口用 document.createElement（模块顶层执行） | 34 个包（含 debug 用 process） | 包内 .d.ts 齐全 | MIT | 失败：check/package 能过，运行时探针报 document is not defined（§1.2 证据 3） | 否决（D2） |
| markdown-it | 14.3.4 | 默认 HTML 字符串；md.parse() 给 token 流（flat 数组，需自己配对嵌套） | 无 DOM/eval（纯 JS 解析器，未逐文件审计） | 6 个：argparse、entities、linkify-it、mdurl、punycode.js、uc.micro | @types/markdown-it（需另加） | MIT | 未实测（仅查本机 bun cache 的 package.json） | 不选：HTML 优先形态与 marked 一样要绕道 token，且 6 依赖 + 类型外置，劣于 marked 的零依赖自带类型；留作备选路线（unverified：未在 NSH 跑过） |
| commonmark | 0.31.x | AST + Walker（形态好） | CJS 为主 | 0~1 | 无自带 TS 类型 | BSD-3-Clause（包面口径，未核） | 未实测；本机 bun cache 未找到该包 | 不选：CJS 入口在 NSH ESM bundle 里的互操作未验证（unverified），且无类型 |
| snarkdown 类极简解析器 | — | HTML 字符串 | 浏览器构建用 DOMParser（通行实现口径，unverified：本机 cache 无此包，未核源码） | 0~1 | 无 | MIT | 未实测 | 不选：输出 HTML 字符串在 JS 层无渲染出口（TextView 原生 html/markdown 入口是该限制的例外，见证据 4）+ 极简正则对嵌套/未闭合 fence 的鲁棒性最差 |

选型逻辑一句话（两轮探针后修正）：NSH 的一等公民是其自有原语 TextView——markdown 解析、排版、流式与代码高亮都在运行时原生完成，app 侧只剩 classes、link 拦截与 code 接管三件小接线；JS 库路线（marked lexer）实测同样可用，但要多背一个依赖与自写渲染层。mdast 栈死在沙盒、HTML 字符串类库在 JS 层无渲染出口（证据 4 的限定口径），markdown-it/commonmark/snarkdown 未经实测且不占优。
### 1.2 实测证据（全部在 /tmp 副本，挂载点零改动）

方法：复制 apps/panel 到 /tmp/oir196-exp/panel，在副本里改 App.tsx 引用候选库、加依赖、跑 nsh check / nsh package --target web / 写探针测试跑 nsh test，最后查产物 bundle。挂载点未留任何实验文件。基线与各组数据如下：

证据 0（基线：deps 能否打包）—— 造最小纯 JS 包 tinydep（node_modules/tinydep，package.json 带 types/exports），在副本 App.tsx 里 import 并渲染其返回值：
- nsh check 通过；nsh package --target web 通过，产物 app js 45.8 KB（raw），bundle 内可 grep 到 TINYDEP: 字符串。结论：NSH bundler 会解析并内联 node_modules 里的 ESM 依赖，自带 .d.ts 时类型也通。

证据 1（沙盒边界：DOM 与 eval 各是什么下场）—— 副本加 evil() 分别用 document.title 与 eval：
- document：nsh check 直接失败，error TS2584 Cannot find name 'document'（NSH 类型面无 DOM lib）。结论：DOM API 在类型层被拒。
- eval：nsh check 通过、nsh package 通过（打出 CSP script-src unsafe-inline 警告，eval 原样进 bundle），但探针测试在 nsh test 引擎里调用得到 ReferenceError: eval is not defined。结论：eval 能过检查与打包、死在运行时——只看 check/package 绿灯会误判可行性，必须有运行时探针（这正是证据 3 的翻车方式）。
- 运行时 globalThis.document 为 undefined（探针实测）。

证据 2（marked 18.4.4 lexer：全通）—— 副本 node_modules/marked 取自本机 bun cache（marked@18.4.4，与 bun add 可离线装的版本一致），package.json 无 dependencies、license MIT、main/module 均为 lib/marked.esm.js（66 KB 未压缩）、types 指向 lib/marked.d.ts：
- nsh check 通过；nsh package --target web 通过，产物 app js 109.4 KB raw / 34 KB gz（对比证据 0 的 45.8 KB / 14 KB，净增约 64 KB raw / 20 KB gz）；
- 运行时探针（临时测试 import marked 后 lexer 解析标题/段落/列表，日志输出 MARKEDPROBE heading,space,paragraph,space,list）：通过（47/47）。token 树在 NSH test 引擎里正常生成；
- 源码审计：marked.esm.js 中 document、eval、new Function 出现次数均为 0。

证据 3（micromark/mdast 栈：打包绿、运行时死）—— 副本 bun add mdast-util-from-markdown@2.0.3（离线命中 cache，装入 34 个包：micromark、micromark-core-commonmark、各 micromark-util-*、decode-named-character-reference、debug 等）：
- nsh check 通过；nsh package --target web 通过，产物 app js 101.1 KB raw / 30 KB gz（比 marked 还略小）——只看这两步会得出可行结论；
- 运行时探针（同款临时测试 import fromMarkdown 并解析）：error bundle failed: Error: document is not defined，整文件加载即失败（不是单个断言失败）；
- 根因：decode-named-character-reference 的 exports 中 browser 条件指向 index.dom.js，该文件顶层执行 document.createElement 与 element.innerHTML。NSH 解析器选中 browser 入口，而沙盒无 document，模块初始化即抛。web package 能过，是因为浏览器宿主真有 DOM，把这个雷掩盖了；NSH test 引擎与原生宿主没有；
- 能否绕：理论上可尝试让 bundler 选 default 入口（纯 JS 版用 character-entities 表），但 NSH 0.11.1 未见可控 exports condition 的配置面（unverified：未找到开关），且 34 包里还有 debug（依赖 process）等第二风险点。为一个已被 marked 与 TextView 平替的路线去赌解析器配置，不值。记为 failed direction：mdast 栈。

证据 4（JS 层 HTML 输出的渲染面，口径限定）—— 查本机 NSH 0.11.1 生成类型（.nsh/types/nsh/）：无 innerHTML、dangerouslySetInnerHTML、DOMParser 类出口；Text 只能靠嵌套子 Text 与 class 样式。所以在 JS 层构造 HTML 字符串再试图渲染的路线（marked.parse、markdown-it 默认输出、snarkdown）整体不成立。注意此结论的限定口径：它只否决 JS 库吐 HTML 字符串的形态，不否决宿主原生渲染——TextView 的 html 与 markdown 入口本身就是一等公民（见证据 5），初稿曾由此误推出「必须走 token/AST 转 TSX」，本轮已修正。链接打开走 openUrl（nsh 导出，类型注释明示它对非绝对、javascript:、data:、file: URL 抛 TypeError）；在 TextView route 下链接行为由 links 模式与 openUrl capability 决定（证据 5(d) 与第 4 节第 2 项）。

证据 5（TextView 原生原语：(a)-(f) 探针全过，D1 改判依据）—— 在 /tmp 副本 panel 上执行：先 nsh check 生成类型并通读 base.d.ts 的 TextViewProps、TextViewClasses、TextViewDocument、MarkdownOptions，再跑探针：
(a) 运行时 parse 探针（nsh test，临时 tvprobe.test.ts）：TextView.parse(富样本) 日志 TVBLOCKS heading,paragraph,list,blockquote,codeBlock,rule,table；段内 inline 为 text,strong,text,emphasis,text,code,text,link,text,link,text；嵌套列表保留（items 第 1 项 children 为 paragraph,list）；codeBlock lang=ts、code 为 let x=1；plainText 输出正常（script 标签内容被丢弃）；流式探针 TVSTREAM paragraph inline=text,strong（未闭合粗体经 streaming:true 按闭合解析）。合并运行 48/48 通过。
(b) web 目标渲染（最小 App 只放 TextView 各实例，nsh package --target web 后无头 Chrome 经 CDP 渲染；截图存 /tmp/oir196-r2/tv-shot.png）：innerText 含 Head、bold、ital、code、ok、bad、列表符、quote、let x=1、CUSTOMCODE:ts:let y=2、Stream unclosed，无字面 markdown 语法残留；截图确认 heading 大号粗体、strong 粗、emphasis 斜、code 等宽块、link 青蓝下划线、代码块深底与语法高亮（let 紫色）、quote 左竖线、嵌套列表层级标记，子集全部带样式可辨。
(c) tone 覆盖：classes 设 root、paragraph、code、link 四 part 为 text-primary-foreground，包在 bg-primary 容器中，CDP 读计算样式 BUBBLE SPAN color=rgb(37, 41, 37)（即 primary-foreground 的色值），强制上色生效；精确 prop 形状即 TextViewProps.classes（类型 TextViewClasses，逐 part class 字符串，另有 styles 逐 part 内联样式）。结论：onPrimary 用户气泡场景可解（分工见第 2.4 节）。
(d) 链接：links 为 report（默认）下 onLinkPress 收到 url 且不打开任何东西——点击 oklink 得 CLICKED:REPORT:https://example.com，点击 badlink 得 CLICKED:REPORT:javascript:alert(1)，两次 location 均不变；解析层不清洗（TVLINK 探针：https、javascript:、相对路径、#anchor 四个 url 原样进 AST），过滤必须在 onLinkPress 处理器里做（第 1.4 节五例）。links 为 open 点击 https 链接在本机 nsh.json（无 openUrl capability）下不导航、页面不崩，控制台明示 openUrl 的 https URL 未被授予、须在 capabilities 加入 openUrl（true 或带 schemes 的对象）。是否授予是 Jun 的决定（第 4 节第 2 项），不默认授予。
(e) renderCodeBlock：签名 (value: TextViewCodeBlock) => JSX.Element，value.code 与 value.language 实测（CUSTOMCODE:ts:let y=2）；可返回任意自有 View（探针中返回 Surface 样式容器加 Text）。streaming 语义：options 设 streaming:true 时未闭合语法按闭合显示（unclosed 渲染为粗体词、无字面星号），且类型注释称块按位置复用、只重渲染变化块——流式回复直接用此模式，无需 JS 层增量解析。
(f) 体积：基线 panel web 构建 app.js 45.7 KB raw / 14 KB gz、主 wasm 4.6 MB、整包 6.3 MB；在同一 panel 上加一行 TextView 用法后 app.js 仍 45.7 KB（增量为零，TextView 在运行时 wasm 一侧），但主 wasm 7.3 MB 且新增 nsh-math wasm 1.5 MB，整包 10.5 MB。即 TextView 路线多背约 4.2 MB 运行时体积（换得零新依赖、原生排版与高亮与流式），marked 路线多背约 64 KB raw app.js（20 KB gz）。体积取舍列第 4 节第 1 项待 Jun 确认；按探针四门槛（子集渲染、tone、链接拦截、运行时可用）全过的既定规则，主路线改判 TextView。
### 1.3 决定与集成方式（D1/D3，TextView 主路线）

- 零新依赖：不加 marked、不改 apps/panel/package.json、不动 bun.lock。Markdown 渲染全部走已在 nsh/base 内的 TextView。
- 分层（t03 落地）：
  - apps/panel/src/lib/markdown.ts（纯函数，无 TSX）：只放与 TextView 无关的纯逻辑——linkActionFor(url, canOpen) 五例分类（第 1.4 节）与 toneClasses(tone) 的 class 映射字符串；nsh test 可测，且不 import 任何解析库。
  - apps/panel/src/ui/Markdown.tsx：薄封装 TextView（props/options/classes/links/renderCodeBlock 的接法见第 2.4 节），不自己解析 markdown。
  - apps/panel/src/ui/CodeBlock.tsx：经 renderCodeBlock 接入（第 2.4 节）。
- marked 备选存档：证据 2 与附录探针证明 marked lexer 路线随时可复活（换 wrapper 即可），但本轮不采用、不预埋双路线代码（避免 hybrid 维护面）；回退触发条件仅限 TextView 出现探针外实测故障。
- 安全红线（review 把关）：禁止 links 设为 open（除非第 4 节第 2 项 Jun 已批准并落地 capability）；禁止 onLinkPress 处理器直接 openUrl 而不经 linkActionFor 过滤；禁止把原始 html 入口当 markdown 用（wrapper 固定 options.html=false，见第 1.4 节）。

### 1.4 覆盖契约（TextView 原生面）与 wrapper 收窄项

required 子集与 TextView 原生覆盖的对应（探针 (a)(b) 已实证，节点名引 base.d.ts 的 TextViewBlock 与 TextViewInline）：

| required 子集 | TextView 原生形态 | wrapper 额外工作 |
|---|---|---|
| heading 1-6 | heading{level, content} | 无（默认排版带样式；tone=onPrimary 经 classes 改色） |
| bold / italic | inline 的 strong / emphasis | 无 |
| inline code | inline 的 code | classes.code 可改色（onPrimary 场景） |
| code fence | codeBlock{language, code, wrap} | 定版路线 B：renderCodeBlock 接管为自有 CodeBlock（text-code 琥珀字在 bg-background 盒面，8.20:1）；原生路线 A 的注释 token 在原生盒面仅 2.39:1 不达 AA——逐 token 对比与路线取舍见 §2.4 定版记录 |
| link | inline 的 link{url, content} | links 为 report 加 onLinkPress 经 linkActionFor 过滤（五例见下） |
| list（含嵌套） | list{ordered, items 的 children} | 无 |
| quote | blockquote{children}（含 GitHub alerts 变体） | 无 |
| paragraph | paragraph{content} | 无 |
| hr | rule | 无 |

原生多出且直接受益的：table（真表格渲染，旧子集只能降级纯文本）、task list、footnote、details、math 公式、strikethrough/underline 等行内样式。无子集缺口。

wrapper 收窄项（options；语义见 MarkdownOptions 类型注释，t03 落地时以 web 复验为准）：
- options.html=false：markdown 内的原始 HTML 一律按字面显示（literal inline fallbacks 按文本展示）。理由：chat 文本是模型与用户原文，HTML 应字面可见，且与下条转义结论一致。不开 true 的简单 markup 渲染（避免模型输出的 HTML 改变版面与信任边界）。
- options.images=false：图片显示 alt 文本。理由：只读观察面不加载外链图片（web 包 CSP 的 img-src 只允许 self/blob/data，外链图本会被挡而出破图）。若 Jun 后期要图片渲染，翻此开关即可（第 4 节备忘）。
- 其余 options（math/alerts/links/frontmatter/mdx）取默认：math 与 alerts 开（原生能力）、links 开（靠 report 模式管控打开行为，关了会丢链接可辨识性）、frontmatter 与 mdx 关。

安全链接五例（linkActionFor(url, canOpen) 的全部分类，t03 单测逐例断言；判定顺序即五例顺序）：
1. https 绝对链接（https://example.com，含大小写不敏感的 HTTPS:// 前缀，trim 并剔除控制字符后判定）：canOpen=true 时动作 open（openUrl），canOpen=false（未批 capability 前的默认）时动作 ignore（不打开，可记录）。
2. javascript: 链接（含 JaVaScRiPt: 大小写变体与控制字符混入）：动作 reject（不打开）。
3. data:/file:/mailto:/tel: 与 http:// 等非 https scheme：动作 reject（capability 若授予也只含 https，明文 http 不放行；本面板对 mailto 与 tel 亦无打开诉求）。落地注记（t03 裁定，t08 对账）：除 fallthrough 默认 reject 外只有 https 例与 #anchor 例外，http:// 不因 canOpen=true 而放行。
4. 协议相对链接（//example.com/path）：动作 reject（无 scheme 不猜测，等同不安全）。
5. 文档内锚点（#anchor、#footnote-label）与相对路径（/path 与裸相对路径 foo/bar）：锚点动作 ignore-anchor（TextView 在 open 模式下对锚点也只上报，由 app 决定，默认不动；docs 内锚点滚动跳转 deferred）；相对路径（含裸相对路径 foo/bar）动作 reject——属上文 fallthrough 默认 reject，linkActionFor 不对相对路径做猜测打开。

转义结论（修正旧口径）：不再声称靠不构造 HTML 字符串结构性防注入；实际防线三层——(i) options.html=false 使源 HTML 字面显示，不被解读；(ii) 探针实测 script 标签内容在默认模式下即被丢弃、不执行（plainText 不含），开 html=false 后更精确为字面文本；(iii) 链接打开行为只发生在 linkActionFor 放行的 https 例上。验收仍以字面可见为准：含 script 标签的段落渲染后 innerText 出现原文标签字面（html=false 时）且无脚本执行。

流式约定：直播中的 assistant 文本传 streaming=true（未闭合语法按闭合渲染、按块复用，探针 (e)）；历史文本传 streaming=false 或省略。空字符串交给 TextView 空渲染，wrapper 不特判。

t03 单测面（src/lib/markdown.test.ts，nsh test）：linkActionFor 五例——例 1 用 https://example.com 与 HTTPS://EXAMPLE.COM（断言 canOpen=true 时 open、false 时 ignore）、例 2 用 javascript:alert(1) 与 JaVaScRiPt:alert(1)、例 3 用 data:text/plain 与 mailto:a@b.c、例 4 用 //example.com/path、例 5 用 #anchor 与 /relative/path；另断言 http://example.com 与裸相对路径 foo/bar 均 reject（t03 落地新增用例，补 fallthrough 裁定；逐例不合并断言）；toneClasses 两态映射（default 为空映射、onPrimary 含 root/paragraph/code/link 的 primary-foreground 前景类）；另可选一条 TextView.parse 覆盖断言（富样本块类型序列含 heading/paragraph/list/blockquote/codeBlock/rule/table，作为原生覆盖回归哨兵）。
## 2. Component library

### 2.1 盘点：已有两层（均经实读确认）

第一层 apps/panel/src/ui（现有，只有两个文件）：

| 组件 | 文件 | 已确认 props | 备注 |
|---|---|---|---|
| Dot | src/ui/Dot.tsx | { tone: Tone; pulse?: boolean }，Tone = primary/success/warning/error/muted/hollow（定义在 src/lib/board.ts） | 渲染 h-2 w-2 rounded-full 的 View，tone 映射到 bg-primary/bg-success/bg-warning/bg-destructive/bg-muted-foreground/border，pulse 加 animate-pulse。保留，API 不变 |
| Field | src/ui/Field.tsx | label, value, onChange(value), error?, help?, masked?, keyboardType?, returnKeyType?, onSubmit?, ref? | 包 nsh/base 的 Input：可见 label、error/help 行、accessibilityState.invalid 与 describedBy 挂载。保留，API 不变（DaemonSwitcher 已在用） |

第二层 nsh/base（NSH 0.11.1，本机 nsh check 在 /tmp 副本生成的 .nsh/types/nsh/base.d.ts 实读；import 路径均为 "nsh/base"）：

| 原语 | 已确认 props/行为（类型原文要点） | 现状用处 |
|---|---|---|
| Button | disabled, selected, busy, expanded, hasPopup, accessibilityLabel, accessibilityHint, role, hitSlop, children, onPress/onPressDown/onPressUp。类型注释明示它对样式零主张（look 全留给 app 的 class/style） | DaemonSwitcher、ConversationSheet 已直接用（手写 class 字符串拼变体） |
| Sheet | side（top/bottom/left/right), open, onOpenChange({open, reason}), popupClass, backdropClass, autoFocus 等；modal 语义：打开期间焦点陷阱、Esc/backdrop 关闭；内容每次打开重建 | ConversationSheet 已用（side=right, w-[560px]） |
| Dialog | open, onOpenChange, accessibilityLabel, animation, backdropClass, class | DaemonSwitcher 加 daemon 弹窗已用 |
| Popover | popupClass, trigger | DaemonSwitcher 已用 |
| ContextMenu | trigger, children（菜单项每次打开时生成）, presentation（auto/popover/sheet), popupClass, offset, margin, disabled, onOpenChange；次键点击/长按/Shift+F10/Menu 键打开。另有 items/onSelect 数据形态，但类型注明仅 iOS/Android 系统菜单用，web/桌面走 children | 未用，本轮卡片右键菜单用它（注：ContextMenu wrapper 已于 t10 删除，见 §3.3） |
| Menu / MenuItem / MenuSeparator / MenuBar / MenuButton | MenuItem 已确认字段：disabled, destructive（data-destructive 样式钩子）, checked, role, closeOnSelect，及 onSelect 类回调（以类型为准） | 未用，ContextMenu 的子项用 MenuItem |
| Collapsible | open（受控，app 持状态）, reveal（原生高度弹簧动画）, revealSpring, content（关闭时不在树中，只在 open 时渲染）, children（常显区，trigger 由 app 自己放一个可按的 View 并翻转 open）；类型注明内容关闭时 out of the tree | 未用，ToolGroup 与 jobs 折叠用它 |
| TextView | markdown/html/document 三入口；parse 静态解析；classes/styles 逐 part 上色（根 class 的文本样式传导各 part）；links=report（默认，onLinkPress 上报不开）或 open（走 openUrl 能力）；options={{ streaming: true }} 对流式半成品按闭合处理且按块复用；renderCodeBlock/renderCustom/renderImage/renderMath 接管点；codeBlockActions 内置 copy 动作 | 未用，本轮 chat 渲染主路线（D1，证据 5 按 (a)-(f) 逐项实测） |
| Accordion 全家、Command、HoverCard、AlertDialog、Toast/ToastStack、Tooltip | 类型中均存在（declare const 已确认）；具体 props 未逐一实读，接线任务按 .nsh/types/nsh/base.d.ts 对应行确认 | 未用，本轮不接（见 §2.2 deferred） |

不存在（同类型文件 grep 为零，本机实测）：Badge、Icon、Card/Surface、Separator。这四个是真缺口；其余缺口是「原语没有 token 变体外衣」。

### 2.2 t02 最小绑定清单（binding：必须交付与延后项点名）

t02 只做下面 6 件，全部在 apps/panel/src/ui/ 新增文件（Dot/Field 不动 API），并附纯函数单测（src/ui/ui.test.ts，只测 class 映射表与注册表之类纯逻辑，不测渲染）：

必须（6）：
1. Icon.tsx（图标注册表内置于同文件或 icons.ts）：6 个图标 x, chevronDown, chevronRight, plus, check, gitBranch。不增不减（缺了在任务里补注册属于同一任务内扩充，需在本节清单外注明理由）。externalLink 本轮移出绑定清单：TextView 的链接是原生样式 span，wrapper 无法在其后拼尾随图标，卡片菜单项也以文字标签为准，无真实消费点；出现消费点（如链接行级 UI）时再增补注册。落地注记（t08 对账）：t02 实际交付 7 个图标，externalLink 作为已接受的超额保留（ui.test.ts 断言 ICON_NAMES 恰为 7 项），本节「6 个、不增不减」的不变量就此被取代；Icon 落地 props 另有可选 tint（草案只有 class，见 §2.3 落地注记）。
2. Button.tsx：包 base Button 的变体封装（variant primary/outline/ghost/danger × size sm/md/icon）。
3. Badge.tsx：tone 徽标。
4. Surface.tsx：卡片容器。
5. ContextMenu.tsx：包 base ContextMenu + MenuItem 的数据驱动菜单（CardContextMenu 语义由此封装承载）。（注：ContextMenu wrapper 已于 t10 删除，见 §3.3）
6. Collapsible.tsx：包 base Collapsible 的受控折叠行（trigger 行内置）。

明确延后（不在 t02，后续任务按 §1/§3 需要时做，勿在 t02 顺手实现）：
- Markdown 组件与 lib/markdown.ts、CodeBlock：归独立的 markdown 任务（t03，后文 §2.4 给完整规格，该任务的 runner 不需要重新调研）。
- Tooltip 封装、Command（命令面板）、Toast、Accordion、MenuBar、Separator 组件：本轮无消费点。Separator 需要时用 View 的 border-t class 一行解决，不单独立件。
- Dialog/Popover/Sheet 的 ui 封装：现状直接用 base 原语且写法正确（DaemonSwitcher/ConversationSheet），封装无收益。
- Icon 超过已落地 7 个的扩充（search、copy、message、wrench 等）：等消费点出现再加；尤其 copy 依赖剪贴板 API 是否存在（unverified，见 §4）。
- 语法高亮、GFM 表格真渲染、图片渲染、task list：均由 TextView 原生渲染（§1.4），无 JS 层降级处理；高亮最终路线为 B（t07 定版，renderCodeBlock 接管 CodeBlock 单色，§2.4），图片仍按 §1.4 收窄为 alt 文本。

### 2.3 t02 六件 API 草案（props 均为草案，类型以此为准微调命名）

通用约束：只用 nsh.json 已有 token 的 class 名（bg-background/bg-surface/bg-card/bg-primary/bg-selection/bg-muted/bg-accent/bg-popover、text-foreground/text-primary-foreground/text-muted-foreground/text-destructive/text-success/text-warning/text-info/text-primary/text-link/text-heading/text-code/text-purple、border-border/border-input/border-primary、focus-visible:border-ring），零新 hex；圆角用 rounded-md（token radius 已在主题里）。变体 class 映射抽为导出的纯函数（如 buttonVariantClass(variant, size): string、badgeToneClass(tone): string），供 ui.test.ts 断言「只含白名单 token、无 hex 字面量」。

1) Icon
- props: { name: IconName; size?: number（默认 16）; class?: string; tint?: IconTint; accessibilityLabel?: string }（落地注记：tint 为 t02 落地新增的可选 prop，草案只有 class；默认 "foreground"，经 iconTintClass 映射为 tint-<tone> class，tone 词表 foreground/primary-foreground/muted-foreground/primary/destructive/success/warning/info/purple）
- IconName = "x" | "chevronDown" | "chevronRight" | "plus" | "check" | "gitBranch"（落地注记：t02 另含 "externalLink" 共 7 项，见 §2.2 落地注记）
- 实现路线（t02 第一个 spike，先于其余组件）：NSH 类型支持从 .svg 导入 ImageAsset（assets.d.ts 声明模块 *.svg），Image 以 width/height 或 viewBox 定尺寸。图标 path 数据取 Lucide 家族的 path（ISC 许可证，复制 path d 字符串进 src/ui/icons/*.svg，viewBox 24，stroke 语义）。上色问题：ImageStyle 是否支持 tintColor 未确认（types.d.ts 有 tintColor 字段但所属样式未逐行核，unverified）。spike 顺序：先试 Image + svg asset + class/tint 上色（web 目标截图验）；若上色不通，退路为按 tone 生成 per-tone svg 副本，stroke 色值抄 nsh.json 现有 token 的 hex（属已有值非新造，须在文件头注明来源）。
- 纯逻辑：ICON_NAMES 注册表导出供测试断言恰为 7 项（t02 落地口径，含 externalLink）且每项有 path 数据非空。

2) Button（ui 封装，文件 src/ui/Button.tsx）
- props: { variant?: "primary"|"outline"|"ghost"|"danger"; size?: "sm"|"md"|"icon"; icon?: IconName; disabled?: boolean; accessibilityLabel?: string; onPress?: () => void; children?: JSX.Element }
- 包装 base Button（nsh/base），onPress/disabled/accessibilityLabel 透传；icon 存在时在 children 前渲染 Icon。
- 变体映射草案：primary = bg-primary text-primary-foreground；outline = border border-border bg-surface text-foreground；ghost = text-foreground（无底色）；danger = border border-border text-destructive；四者共用 hover:bg-selection、rounded-md。size：sm = px-2 py-1 text-xs；md = px-3 py-1.5 text-sm；icon = p-1.5（方正触控区，hitSlop 交给 base Button 的 hitSlop prop 需要时透传）。
- 消费点：Sheet 的 Close（icon 变体 + x 图标）、DaemonSwitcher 的 Reconnect/Disconnect（outline)、Delete（danger)、Cancel（ghost)、Add connect（primary)、+ Daemon（outline + plus 图标）。

3) Badge（src/ui/Badge.tsx）
- props: { tone?: "default"|"primary"|"success"|"warning"|"error"|"muted"|"purple"; icon?: IconName; children: string }
- 形态：flex-row items-center gap-1 rounded-full border border-border px-1.5 py-0.5，文字 text-xs。tone 映射：default = bg-surface text-foreground；primary = bg-primary text-primary-foreground（border-primary);success = text-success;warning = text-warning;error = text-destructive;muted = text-muted-foreground;purple = text-purple。Dot 的 Tone 词表与 badge tone 有意对齐但不复用类型（Dot 面向点、Badge 面向 pill 文字）。
- 消费点：子会话计数（gitBranch 图标 + N)、tool group 计数、Sheet 头状态文字（可与 Dot 并存，文字部分改 Badge）。

4) Surface（src/ui/Surface.tsx）
- props: { tone?: "surface"|"card"|"background"（默认 surface); class?: string; onPress?: () => void; children: JSX.Element }
- 包装 View：rounded-md border border-border p-3，tone 映射 bg-surface/bg-card/bg-background；onPress 存在时透传给 View（卡片整卡可点）。
- 消费点：SessionCard、tool_call 卡、daemon 连接行、Sheet 内分组容器。

5) ContextMenu 封装（src/ui/ContextMenu.tsx，导出 CardMenu 或同等命名）（注：ContextMenu wrapper 已于 t10 删除，见 §3.3）
- props: { trigger: JSX.Element; items: MenuItemData[]; onSelect: (id: string) => void; popupClass?: string }
- MenuItemData = { id: string; label: string; icon?: IconName; disabled?: boolean }
- 包装 base ContextMenu（trigger 透传、children 为 items 映射的 base MenuItem，MenuItem 的 onSelect 回调转 onSelect(id)）。默认 popupClass 给 bg-popover border border-border rounded-md p-1（token 已有）。
- 纯逻辑：items 到 MenuItem 的映射是渲染层行为，不强求单测；包装层不判断 action 是否只读（只读约束在调用方给的 items 清单上，§3.3）。
- 明确不支持（t02 不做）：submenu、可勾选 checked 项、键盘快捷键标签渲染。

6) Collapsible 封装（src/ui/Collapsible.tsx）
- props: { open: boolean; onToggle: () => void; title: string; summary?: string; badge?: string; children: JSX.Element }
- 受控模式（与现状 expanded record 信号同构，调用方持 open 状态）。内部用 base Collapsible：children（常显 trigger 行）= 一行可按 View（onPress=onToggle, role button, accessibilityState expanded）：chevronDown/chevronRight 图标（随 open 切换）+ title（text-xs font-medium text-foreground）+ summary（flex-1 text-xs text-muted-foreground）+ badge 存在时 Badge；content = 调用方 children。
- 消费点：ToolGroup（chat 任务的分组数据，§3.2）、ConversationSheet 的 jobs/swarm 折叠行、custom 事件折叠行。
### 2.4 Markdown 任务（t03）规格（TextView 路线，独立任务完整交接）

t03 交付三件：src/lib/markdown.ts（纯函数：linkActionFor 与 toneClasses）、src/ui/Markdown.tsx（TextView 薄封装）、src/ui/CodeBlock.tsx，外加 src/lib/markdown.test.ts。依赖面：零新增依赖（TextView 是 nsh/base 原生原语，不需要任何 deps 刷新）；唯一可能的条件改动是第 4 节第 2 项 Jun 批准 openUrl capability 时的 apps/panel/nsh.json——该文件须由 lead 先加入 t03 的 files 再执行，本任务不自行扩面。fresh runner 按第 1 节加本节（含第 2.4 的 prop 形状，全部已经探针验证）即可开工，不需要重做调研。

Markdown 封装（src/ui/Markdown.tsx）API 草案：
- props: { text: string; tone?: "default" | "onPrimary"; streaming?: boolean; canOpen?: boolean; class?: string }
- 渲染形态：TextView 设 markdown=text、options={{ html: false, images: false, streaming: streaming ?? false }}、links="report"（report 是 TextViewLinks 类型的默认值，显式写出以示红线）、classes=toneClasses(tone)、onLinkPress=处理器、renderCodeBlock=(v) => <CodeBlock text={v.code} lang={v.language} />。
- toneClasses（纯函数，落 lib/markdown.ts）：tone=default 时返回 undefined（用 TextView 原生 token 配色）；tone=onPrimary 时返回 { root: "text-primary-foreground", paragraph: "text-primary-foreground", code: "text-primary-foreground", link: "text-primary-foreground" }（探针 (c) 已验证 root 与 paragraph 强制色生效；code 与 link 两 part 同理以类覆盖原生色）。user 气泡只传 onPrimary，assistant 直排用 default。
- onLinkPress 处理器：取 event.url（TextViewLinkPressEvent 形状已确认：{ url, modifiers }），经 linkActionFor(url, canOpen ?? false) 分流——open 时才 openUrl(url) 并吞掉拒绝错误（capability 未批时 open 分支不会被达；万一 openUrl 抛错只记录不崩溃，因为报告模式下锚点与杂链接都走到这里）；其余动作一律不打开。canOpen 的真值来源是 Jun 对第 4 节第 2 项的批准状态，批前恒 false。
- streaming：直播 assistant 文本传 true（未闭合语法按闭合渲染，探针 (e)）；历史与 user 文本传 false 或省略。

CodeBlock（src/ui/CodeBlock.tsx，经 renderCodeBlock 接入）：
- props: { text: string; lang?: string | null; maxLines?: number }；renderCodeBlock 回调把 TextViewCodeBlock 的 code 与 language 喂进来（已验证可返回任意自有 View）。
- 形态（t07 定版）：View（bg-background border border-border rounded-md p-2）内 Text（font-mono text-xs text-code）。CodeBlock 双重角色：经 Markdown 的 renderCodeBlock 接管全部围栏代码块，同时保留 ui/index.ts 的独立导出（截断纯函数 truncateLines 供外部使用）。
- 截断纯函数（导出可测）：truncateLines(text, maxLines?) 返回 { shown, hiddenLines }，按行切、超限时 shown 为前 maxLines 行；组件在 hiddenLines 大于 0 时追加 muted 行（形如 … N more lines）。maxLines 缺省不截断。
- 路线定版（t07，以深色方案多 token 实测为准；探针在 /tmp 副本用 CDP Emulation 强设 prefers-color-scheme=dark，主题为面板自身 nsh.json cssVars，样本含 ts/rs/python 三围栏的注释/关键字/字符串/数字/函数调用/标点加普通段落；截图 /tmp/oir196-t07-ab.png（captureBeyondViewport 渲染 artifact：路线 B 的区块被画成一字一行，颜色/配对不受影响，证据以逐 token 像素采样为准；viewport-fit 重截正确显示）：逐 token 前景取计算样式并与截图内相邻盒面像素配对核验——A 盒面主色像素 rgb(62,66,61)、B 盒面 rgb(37,41,37)，与计算样式一致；截图人工阅览工具无输出，故以像素采样为准）：
  - 路线 A（不接管，classes.codeBlockCode="text-code"，原生 palette）：各 token 对原生盒面 rgb(62,66,61) 的对比度为注释 rgb(125,122,114) 2.39:1、关键字 rgb(196,167,255) 5.03:1、纯文本/标点（即 text-code 琥珀 rgb(243,184,0)）5.69:1、变量/数字 rgb(245,178,122) 5.62:1、函数调用 rgb(130,184,255) 5.00:1、字符串 rgb(159,214,138) 6.07:1、rust 宏 rgb(111,211,216) 5.84:1。多数 token 达 AA，但注释在 ts/rs/python 三样本中均为 2.39:1，低于 4.5:1 目标，路线 A 整体不达标。
  - 路线 C（先行核查）：生成类型 .nsh/types/nsh/base.d.ts 的 TextViewClasses 与 TextViewStyles 只有 codeBlock/codeBlockHeader/codeBlockScroll/codeBlockCode/code 等整块分槽，没有逐 token 种类（keyword/string/number/comment/function）的分槽（EditorToken 仅供编辑器装饰色，非 TextView），无法按 token 种类重着色。退而求其次的整盒改色变体 C1（classes.codeBlock="bg-background"）实测盒面变 rgb(37,41,37)，注释升至 3.44:1 仍低于 4.5:1；C2（codeBlock="bg-black"）纯黑盒面下注释 4.90:1、其余 token 均达标，但纯黑不在 §2.3 的 token 色板内、与主题盒面（muted rgb(62,66,61)）脱节，不采用。
  - 路线 B（定版落地）：renderCodeBlock 接管为 CodeBlock 单色，全部代码文本统一 text-code 琥珀 rgb(243,184,0) 在 bg-background rgb(37,41,37) 盒面上为 8.20:1，所有 token 种类同值达标；语言标签 muted rgb(140,143,137) 在同一盒面为 4.50:1。代价：丢失原生逐 token 高亮与原生盒面的 actions 外壳（含内置 copy 动作已无），以可读性优先；长行现在换行（CodeBlock 的 Text 未设 wrap={false}、TextViewCodeBlock.wrap 未透传，原生为横向滚动）。onPrimary 场景：CodeBlock 盒面恒为 bg-background，置于 bg-primary 用户气泡内时琥珀字对盒面仍为 8.20:1，气泡外段落仍走 toneClasses 的 primary-foreground，围栏在两种 tone 下均可读。
  - 旧 9.42:1 声明撤回：该数字把琥珀前景误配了 sidebar 底色 rgb(27,29,27)（对该错误组合的算术本身为 9.42）。与实际相邻盒面正确配对后，琥珀对原生盒面为 5.69:1、对 CodeBlock 的 bg-background 盒面为 8.20:1。同时须注明：t05 spot-check「原生 token 普遍 1.35–2.03:1、紫 rgb(130,80,223)、rust rgb(149,56,0)」是原生 palette 的 LIGHT 方案颜色（无头 Chrome 默认 prefers-color-scheme），而面板主题固定深色、t07 探针强设 dark 后测得的是 DARK 方案变体（关键字 rgb(196,167,255) 为 5.03:1 等）；原生 palette 随 prefers-color-scheme 切换，故两组数字并存而非互相否定。路线 B 决定仍成立：A 在深色方案下注释 2.39:1 不达 AA（且无逐 token 重着色入口），在浅色方案下多数 token 亦不达 AA，故定版 B 而非 A。
  - classes.codeBlockCode 的保留：Markdown 仍传 codeBlockCode="text-code"（两 tone 一致），接管后围栏由 CodeBlock 内部的 text-code 类实际着色，该 classes 项对被接管的围栏不再生效，仅在原生渲染路径下给纯文本 run 着色，保留它使两条路径的声明一致。

t03 任务单（fresh runner 顺序执行）：
1. 基线确认：在挂载点 apps/panel 跑 nsh check 与 nsh test，记录全绿（存量 46 例）。
2. 落 src/lib/markdown.ts（linkActionFor 五例分类、toneClasses 两态）与 src/lib/markdown.test.ts，跑 nsh test 全绿。
3. 落 CodeBlock 与 Markdown 封装；按探针 (b) 方法渲一次真文本样本（标题/粗斜/行内 code/围栏 code/双链接/嵌套列表/quote/user 气泡 onPrimary 六件齐）截图自查样式，特别复验 (B) 高亮取舍。
4. 若 Jun 已批 openUrl capability（第 4 节第 2 项）：nsh.json 增 capability 后把 canOpen 接为 true 并复验点击 https 链接真打开；未批则保持 false 且在任务报告注明链接点击为 report-only 无动作。
5. 跑 panel gate（scripts/check.sh panel stage：nsh check、nsh test、nsh package --target web、nsh build --split）；记录产物变化回写报告（预期：app.js 几乎不变、wasm 整包上浮，数字以实测为准）。

### 2.5 明确非目标（全组件层横向）

- 不重写 Sheet/Dialog/Popover/Menu 原语；不用 View 手搓浮层（NSH 规范禁止，agent-2 第 2.2 节）。
- 不做全局搜索/命令面板（Command 原语存在但本轮无需求点，deferred）。
- 不做暗色模式切换、主题定制 UI（token 已定死在 nsh.json）。
- 不引入任何新依赖（TextView 是 nsh/base 原生原语；图标走本地 svg path 数据，不装 lucide 包；marked 等 JS 解析库仅作存档备选，不进 package.json）。

## 3. Draft layout（现状骨架换装，非重构）

### 3.1 布局草图（沿用现状结构，标注本轮变化）

现状结构（实读）：App.tsx 顶栏一行（标题 + DaemonSwitcher + flex 占位）→ Board（概览条：五桶计数 + 总量文字；下方 Scroll 横向五列，每列列头 + Each 卡片）→ 选中后 ConversationSheet 以右侧 Sheet 覆盖（560px）。本轮不变此骨架，只做三类事：卡片/顶栏减负（去 cost）、文字控件转 icon、信息密度紧凑（卡片与 Sheet 头部各 1-2 行）、子代理 peers 改为 tab 切换、删除卡片右键菜单（左键开 Sheet），chat 内容换 Markdown/折叠。

草图（变化点用星号）：

```
┌────────────────────────────────────────────────────────────────┐
│ OIR Panel  [● daemon-label ▾(icon)]              [* + Daemon] │  顶栏：去总 cost 文字
├────────────────────────────────────────────────────────────────┤
│ ●N running  ◐N queued  ●N done  ●N failed  ●N stopped          │  五桶计数条（保留）
│ ┌──────────────┐ ┌──────────────┐ ┌──────────────┐             │
│ │● 标题        2m│ │● 标题        …│ │…             │             │  卡片：标题行保留
│ │id · daemon · m│ │               │ │  无右键菜单，左键开│            │  副行保留；meta 行去 cost/tokens(*)
│ │[* 👥⑂ 2]      │ │               │ │               │            │  后代数改 Badge+图标(*)
│ └──────────────┘ └──────────────┘ └──────────────┘             │
└────────────────────────────────────────────────────────────────┘
点卡 → 右侧 Sheet 560px（内部：紧凑头 2 行[标题·id·daemon·状态点+活动文字+×icon关闭 / meta 一行] / 子代理 tab 条[主会话+各子代理，Dot+标题，点 tab 切会话，自根会话 jobs 构建故看子会话时 tab 条仍稳定] / chat List）
```

### 3.2 当前触点清单（文件与行号以本次实读为准，均为近似行号）

去 cost（显示层全删，数据层不动）：
- Board.tsx SessionCard 的 meta 行（约 L56）：tokens↑↓ 与 cost 同行拼接。默认动作：整行删除（卡面只留标题行与副行：id · daemon · model 与相对时间、后代 Badge）。tokens 是否保留见 §4 待 Jun 确认项，默认删。
- Board.tsx 概览条总量文字（约 L150）：N session(s) · cost total。默认动作：只留计数部分（N session(s)），删 cost 段。
- ConversationSheet.tsx 头部 meta 行（约 L257）：model · effort · tokens↑↓ · cost · 相对时间。默认动作：删 cost 段，其余保留（详情页是观察面，tokens 有观察价值）。
- lib 层：detail.ts 的 formatCostMicroDisplay（约 L29 起）与 headerRows 的 Cost 行（约 L56）、board.ts 的 totalCostMicro（约 L87 起）、sessions.ts 的 formatCostMicro（约 L519）。删除顺序：先删所有 UI 调用点，再 grep 残余调用（含测试 detail.test.ts 约 L64 的 header/cost_numeric 断言）一并处理；能删的导出函数删除（减死代码），RootSessionRow 的 costMicro/subtreeCostMicro 数据字段与 sessions.ts 聚合逻辑保留不动（后端数据面不在本轮范围，删字段会牵连 swarm 聚合与测试）。

文字控件转 icon（其余纯文字按钮保留文字，见表注明）：
- ConversationSheet.tsx 关闭钮「Close」文字 Button（约 L247-252）：改 ui Button 的 icon 变体 + Icon x，accessibilityLabel="Close"（Jun 点名的例子）。
- ConversationSheet.tsx tool 卡头行：完成态「✓」/进行态「●」字符（约 L95-97）改 Icon check（完成）与 Dot pulse（进行，复用现有 Dot）；展开箭头 ▾/▸（约 L102）改 Icon chevronDown/chevronRight。custom 行同款箭头（约 L122）、jobs 折叠行箭头同样处理（该 swarm 折叠行已于 t10 删除，改为 tab 条，见下方 t10 段，其余折叠行统一走 Collapsible 封装）。
- DaemonSwitcher.tsx：Popover trigger 的下拉箭头字符改 Icon chevronDown（label 文字保留）；「+ Daemon」改 plus 图标 + 文字（e2e 影响见 §3.5）。Reconnect/Disconnect/Delete/Cancel/Add connect 保留文字标签（动作语义靠文字，icon 化无收益且伤可读性），仅切换到 ui Button 变体（Delete 用 danger）。
- SessionCard 的后代标记「⑂ N」纯文字（约 L58-60）：改 Badge（gitBranch 图标 + 计数），Surface 卡内一行。
信息密度与子代理 tab（Jun 2026-12-31 新反馈，t10 落地）：
- SessionCard 压到 2 行：行1 Dot+标题+相对时间；行2 id · daemon · model 与后代 Badge 内联（flex-row，仅 descendantCount 时显示 Badge），jobsError 行保留。无 per-info 多行。
- ConversationSheet 页眉压到 2 行：行1 标题（text-sm font-semibold）· id · daemonLabel · 状态（Dot+活动文字）内联，Close icon Button 在右（accessibilityLabel 仍为 Close）；行2 meta 一行 model · effort · tokens · 相对时间，loading 与 error 态保留。
- swarm Collapsible 删除，改为 tab 条：detail.ts 的 tabsFromJobs(mainId, payload) 纯函数自根会话的 jobs 树构建 tabs（主会话 tab 在首位 + depth>0 且 sessionId 非空的去重子会话，label 为 row.title，带状态 Dot）。App 的 SelectedSession 持 {baseUrl, rootSessionId, sessionId}：点卡时 rootSessionId=sessionId=被点会话，点 tab 只改 sessionId，故看子会话时 tab 条仍自根会话构建、稳定可见；ConversationSheet 以 rootSessionId（缺省回退 sessionId）取 jobs，真 jobsError 时在 tab 条附近显式 swarm unavailable。空 jobs 树时只剩主 tab。defaultJobsOpen wiring 已全删。
- ContextMenu wrapper 无其他消费者后删除：ui/ContextMenu.tsx、其 ui/index.ts barrel 导出与 ui.test.ts 的 contextMenuPopupClass/menuItemClass 引用一并不存；左键点卡开 Sheet，无右键菜单。

连续 Tool Use 分组缝（chat 任务接入点，非本节布局任务动作）：
- transcript 数据模型在 src/lib/detail.ts：normalizeRestEvent/normalizeStreamEvent 归一为 NormalizedEvent，再由 buildRenderBlocks（约 L460 起）按 messageId 合并 text、按 toolCallId 配对 tool_call，输出 RenderBlock[]（类型约 L444-458：text/tool_call/run_started/run_finished/custom 四类）。ConversationSheet.tsx 的 BlockView 按 RenderBlock 类型分派渲染，List 以 blockKey（board.ts 约 L108）为 key。
- 分组纯函数落点：detail.ts 紧邻 buildRenderBlocks 新增 groupRenderBlocks(blocks): DisplayBlock[]，DisplayBlock = RenderBlock | { type: "tool_group", key, blocks: tool_call 块数组, complete }。规则：相邻 tool_call 块连成 run，run 长度 ≥2 合为一组（run_started/run_finished/custom/text 均断开 run，长度 1 的保持单块原样）；key 取首块 startSeq 拼 toolgroup 前缀（追加帧时首块不变，key 稳定）；complete 为组内全 complete。board.ts 的 blockKey 保持不变（只处理 RenderBlock，签名未动）；落地代码在 ConversationSheet 的 List keyExtractor 内联处理 tool_group：(b) => (b.type === "tool_group" ? b.key : blockKey(b))。
- 渲染接法：BlockView 增加 tool_group 分派 → ui Collapsible（t02 第 6 件）默认关闭，标题形如 N tool calls，summary 为组内最后一个工具名（复用 board.ts 的 lastPendingTool 思路取尾），展开后逐块渲染原 tool_call 卡。单测在 detail.test.ts：空数组、单个 tool 不分组、两个相邻合一组、被 text 断开不合、被 run_finished 断开不合、未完成组 complete 为 false、追加帧后已分组 key 不变。
- 无 composer（重申）：Sheet 内不画任何输入框；List 保持 initialScrollAtEnd 与贴底跟随现状逻辑不动。

### 3.3 卡片右键菜单（已删除，Jun 2026-12-31 反馈）

- 已删除：SessionCard 不再挂 ContextMenu，左键点卡直接打开 Sheet；Open conversation / View swarm 两项菜单与 defaultJobsOpen 预展开 wiring 一并删除。ui/ContextMenu.tsx 无其他消费者，已连同 ui/index.ts barrel 导出与 ui.test.ts 的 contextMenuPopupClass/menuItemClass 引用删除。
- 子代理导航改由 Sheet 内 tab 条承担（见 3.2 节 t10 段）：打开根会话 Sheet 后点子代理 tab 即可切换会话，不再经卡面菜单。
- 明确排除项不变：Stop/Restart/Delete session 等写操作不进面板；panel 的 nsh.json capabilities 仍只有 loopback GET，不为菜单扩 capability。

### 3.4 e2e-web.mjs 需同步的选择器（现行脚本为纯文本 selector，逐项对账）

脚本机制：CDP 的 centerOfText（按可见文本找中心点点击）与 domText（innerText 子串断言）。status quo 清单与本轮动作对应关系：

| 现行 selector | 位置（函数/步骤） | 本轮是否受影响 | 动作 |
|---|---|---|---|
| OIR Panel | 顶栏等待 | 否（标题文字不变） | 无 |
| + Daemon（等待与点击两处） | 顶栏等待、addBtn | 是（按钮改图标+文字） | 改按钮时同步改 selector 为新文字（建议文字作 Daemon；注意 dialog 标题 Add daemon 为小写 daemon 不冲突、primary trigger label 为地址/No daemon 也不含大写 Daemon 前缀冲突需在改时实测 domText） |
| input 元素至少 2 个 + 前两个顺序填充 | querySelectorAll(input) | 否，只要 Dialog 内 Field 顺序 URL→Token 不变、不在其前新增 input | 保持 Field 顺序 |
| Add & connect | 点击连接 | 否（保留文字） | 无 |
| seedId 子串 | 卡片可见断言 + 点卡 | 卡面副行保留 id 全文（§3.2 默认删整 meta 行，但 id 在副行不在 meta 行，安全） | 保副行 id 不变 |
| SEED_PROMPT 子串 | Sheet 历史断言 | Markdown 渲染须保证该纯文本问句在 DOM innerText 中完整连续（inline 渲染不插入分隔符；plain paragraph 单文本节点最稳。user 问句走 Markdown 后仍为一段纯文本，应安全） | 渲染实现时以此为回归断言手测 |
| live marker 子串 | SSE 到达断言 | marker 为 mock 回声的 assistant 文本，落在 text 块不在 tool 块；ToolGroup 默认折叠只收 tool_call 块（折叠时内容不在树中），不影响 marker 可见性。前提：List 初始贴底保持（现 initialScrollAtEnd=true） | 保贴底；若后续 marker 落入折叠区则改断言策略（处理时再议） |
| Close（从未被 selector 点击） | 无 | 图标化安全 | 无（点击路径不变的断言：无） |
| cost 相关文字 | 无 selector 断言 | 删 cost 不破 e2e | 无 |
| Open conversation / View swarm（旧右键菜单项） | 旧 context-menu 步骤 | 已删除（t10） | 改为左键点卡开 Sheet；断言前先真右键点卡 (+ Shift+F10 fallback）尝试开菜单，再断言两项菜单文字 absent（t12：步骤真开菜单，非仅查 DOM） |
| 子代理 tab（子会话标题 / 子会话 id） | Sheet 内 tab 条 | 新增（t10，t12 收紧断言） | 先结构断言 tab 条：主/子两 label 为同一 tab 行内的兄弟节点（同行 y + 公共祖先高度 <100px），且基线根视图内容含根 prompt、不含子回复；点 child tab 后 settle 至子视图独有内容落地（页眉 `<childId> · ` 在、内容区根 prompt 缺席、mock 子回复专属字符串在、loading 消失）再断言；点主 tab 后必须先在 CDP Network trace 观测到根 refetch（`/api/sessions/<rootId>` 或 `/api/stream?session_id=<rootId>`）才断言回主（页眉 `<rootId> · ` 在、内容区含根 prompt、子回复缺席），并在此之后才关 Sheet；child 经 jobs API 在 jobs 树中定位，不假设 sessions 顺序 |

补充：脚本的对话打开步骤靠点 seedId 所在卡面中心点并左键开 Sheet（右键菜单已删除，t10）；Sheet 开闭判定由旧 swarm 行的 event(s) 文字改为页眉 meta 的 effort 文字；tab 点击用 tabPair/settleTabPair（在 Session conversation 内定位主/子同行 tab 对，待坐标 settle 后再点击，避免页眉同名标题误触与 Sheet 移动中误点）。

### 3.5 挂载点零改动复核法（供各任务收尾自查）

本任务结束态应只有 docs/design/panel-ui.md 为新增/修改。复核：git status --porcelain 期望仅该文件（LayerFS 挂载下若 git 不可用，至少 ls apps/panel 确认无 node_modules 软链、无 .nsh 产物目录残留；实验产物全在 /tmp 副本（首轮 /tmp/oir196-exp，TextView 复核轮 /tmp/oir196-r2））。后续任务中仅当 Jun 批准 openUrl capability（第 4 节第 2 项）时才有 nsh.json 预期改动（须由 lead 先把该文件加入对应任务 files），其余仍只允许各自 brief 列明的文件面；任何任务同样禁止手工拷贝的 node_modules 进挂载点。
## 4. 风险与待 Jun 确认

按重要性排序；第 1-3 项建议在相关任务开工前得到 Jun 回复，其余可由各任务 spike 自行烧掉并回写本节状态。

1. （决定）TextView 路线的体积取舍：采用原生 TextView 后零新依赖、原生排版/流式/高亮，但 web 整包由 6.3 MB 增至 10.5 MB（app.js 零增量，主 wasm 4.6 MB 增至 7.3 MB 并新增 1.5 MB 的 nsh-math wasm，证据 5(f)）。备选 marked 路线只增约 64 KB raw app.js（20 KB gz）但要背一个依赖与自写渲染层。panel 为内嵌静态站点，体积敏感度请 Jun 拍板：接受 TextView 体积换原生能力，还是回退 marked 备选（证据 2 与附录探针可复现）。状态：Jun 2026-12-31 已确认，按已落地默认执行（t03 起 +4.2MB 已在构建内），marked 回退仍存档、可逆。
2. （决定）openUrl capability：TextView 的 links 有两态——report（默认，只上报 onLinkPress，什么都不打开）与 open（经 openUrl 打开外部链接，须 nsh.json 授予 openUrl capability，否则运行时拒绝，证据 5(d) 的控制台原文为证）。现状 nsh.json 无此 capability。两个选项请 Jun 二选一：(A) 授予，仅 https（capabilities 写 openUrl 带 schemes 只含 https，或布尔 true，以 nsh.json schema 实测为准），此时只有 linkActionFor 放行的 https 例（五例之例 1）真打开；这会把 apps/panel/nsh.json 加入 t03 的 files（lead 拥有该 map 变更，本方案只提出、不默认执行），与第 0 节 D6「只读观察面」的关系是仅放行出站打开网页这一个方向，不引入任何写操作。(B) 不授予，链接保持 report-only：样式可辨但点击永远无动作（t03 的 canOpen 恒为 false）。按 D6 保守默认先按 (B) 的行为落地，(A) 待 Jun 批准后一行切换；不得在任何任务里静默认定 (A)。状态：Jun 2026-12-31 已确认，按已落地默认执行——nsh.json 无 openUrl capability，Markdown 的 canOpen 恒 false，链接 report-only 点击无动作（https 例动作 ignore）；若将来批 (A)，须同步改 nsh.json 并把 canOpen 接为 true。
3. （决定）卡面信息减负尺度：默认提案是卡面删 cost 与 tokens 两段（只留标题/id/daemon/model/相对时间/后代徽标），Sheet meta 行保留 tokens 只删 cost。若 Jun 认为卡面 tokens 应保留，一行回滚（改回 SessionCard meta 行拼接），不影响其他决定。状态：Jun 2026-12-31 已确认，按已落地默认执行（t04 删除卡面 meta 行 tokens+cost，顶栏删总 cost；Sheet meta 行保留 tokens 只删 cost）。
4. （决定，已被 Jun 2026-12-31 新反馈取代）右键菜单已删除，不再提供 Open conversation / View swarm 菜单项（第 3.3 节）。若期望更多动作，需要先有 daemon 侧写 API 与 capability 变更，那是独立后端任务，不在本 ms 组件/布局范围内。状态：已被 Jun 2026-12-31 新反馈取代，按已删除落地执行——无 Open conversation/View swarm 菜单项，左键点卡直接开 Sheet，子代理导航改由 Sheet 内 tab 条承担（t10，见第 3.3 节）。
5. （决定）icon 化范围的窄口径：本方案把纯文字换 icon 收窄为控件类可图标化元素（关闭钮、折叠箭头、展开状态符、+ Daemon 的加号、后代徽标），Reconnect/Disconnect/Delete/Cancel/Add connect 等动作按钮保留文字标签（第 3.2 节）。这是对 Jun 原话「能用 icon 的地方用 icon」的窄读——若 Jun 期望动作按钮也全部图标化（如删除只剩垃圾桶图标、断开只剩图标），请在本项明示，布局任务按同一批清单改（并同步 e2e 的文字 selector，见第 3.4 节）。状态：Jun 2026-12-31 已确认，按已落地默认执行——Reconnect/Disconnect/Delete/Cancel/Add connect 保留文字标签，仅关闭钮、折叠箭头、状态符与徽标图标化。
6. risk/spike（t08 对账后状态）：已烧掉销项——Icon 上色（tint-* class 落地生效，ui.test.ts 覆盖，见 §2.3 落地注记）；ContextMenu 整卡挂载（t04 已验，后于 t10 按 Jun 反馈删除，见 §3.3）；NSH bundling 依赖（证据 0-2）的结论在 TextView 零依赖路线下 moot；Text 嵌套 onPress 在 TextView 路线下 moot（链接由 TextView 自身处理）。仍 open：flex-wrap、List 虚拟化下长会话贴底的极端样本（见第 7 项）、剪贴板 API（见第 9 项）；每项失败都有本文档的退路，但退路落地会产生决策变更需回写。
7. risk（已大幅缓解）：流式长 transcript 的性能。旧 marked 路线需每帧对整段文本重跑 lexer（与现行 buildRenderBlocks 全量重建同为平方级隐患）；TextView 的 streaming 模式按块复用、只重渲染变化块（探针 (e)），该特定风险消除。剩余风险是 List 虚拟化与 TextView 组合在超长会话下的实测表现，由 chat 任务以长会话样本验证，必要时在该任务内做块级 memo，不改本节契约。
8. risk：原生能力随 nsh 升级的回归面——TextView 的 parse 形态、classes 上色与 links 行为都绑定 NSH 0.11.1 的运行时实现；未来升级 nsh 时需重跑证据 5 的探针 (a)(b)(d) 三项与第 1.4 节单测面。marked 备选存档期间其探针亦在附录可复现（回退成本只在依赖面，不在结论面）。
9. open/unverified：NSH 剪贴板 API（Copy session ID 的前提，及 codeBlockActions 内置 copy 动作在 web 目标的实际行为）未在类型与本轮探针中确认；图片渲染按第 1.4 节收窄为 alt 文本，若 Jun 期望真渲染图片需翻 options.images 并另议 CSP 与加载失败态；user 气泡内 onPrimary 色阶已探针验色值，实际可读性由 chat 任务截图终验。


10. （决定）信息密度收紧（Jun 2026-12-31）：Board 卡片压到 2 行（标题行 + id·daemon·model 与后代 Badge 内联），ConversationSheet 页眉压到 2 行（标题·id·daemon·状态 + meta 一行），不删 meta 内容只并行。状态：t10 落地。
11. （决定）子代理 peers 用 tab（Jun 2026-12-31）：Sheet 内以 tab 条替代 swarm 折叠列表，tab 自根会话 jobs 树构建（App 持 rootSessionId + 当前 sessionId），看子会话时 tab 条仍稳定可见可切回。状态：t10 落地，t12 收紧 e2e 断言——tab 步骤 settle 后以目标视图独有内容（子视图页眉/子回复/根 prompt 缺席、回主页眉/子回复缺席）与主 tab 点击后的根 refetch CDP 观测双重证明切换，见 §3.4。

## 5. 验证结果（t12/t13 收尾复跑，最终 head，2026-12-31）

本节数字来自 t12/t13 在最终 head（124d16424905c06c8f3c857d77466112f888eac6f8ad09f54ff60467fa8188e76c，t13 仅文档/测试收尾）上的本机复跑（`bash scripts/check.sh` 默认 stages + `cd apps/panel && bun run e2e:web`，退出码 0），非抄录各任务报告；与基线对账：rust 890、nsh 87、e2e 29 steps 三项均与预期一致，无差异（t11 时点为 nsh 86、e2e 28，留作历史；nsh 87 为 t12 新增 loadSessionDetail rootSessionId 单测后 86→87，e2e 29 为 t12 新增 root refetch 观测步后 28→29，见下注 t12）。

- 基线 commit：124d16424905c06c8f3c857d77466112f888eac6f8ad09f54ff60467fa8188e76c（t12 landed dev head，t12/t13 最终 head；t13 在其上仅文档/测试收尾；LayerFS 挂载内无 git 元数据，commit 由 t12 landed 记录核对）
- 全量 gate（默认 stages，逐项）：fmt ok / clippy ok / test ok: 890 passed / lite ok / features ok（features:check、features:drift、feature-gate、typecheck 四子项全 ok）/ guardrail ok / lint ok（turbo lint + site schema:check）/ lines300 ok: 505 files, max 300 / boundary ok / panel ok（nsh check + nsh test + nsh package --target web + nsh build --split）；汇总 gate ok
- rust 测试：890 passed（cargo test -p oir，11 个 test binary 汇总）
- nsh 测试：87 passed, 0 failed（panel stage 内 nsh test，t12/t13 复跑复核为 87 tests: 87 passed；t10 删除 ContextMenu wrapper 时一并删除其测试，87→86，t12 新增 loadSessionDetail rootSessionId 单测后 86→87；含 ui.test.ts 对 ICON_NAMES 恰 7 项的断言）
- panel e2e：E2E PASS，29 steps 全部 PASS（STEP 1–29）；截图 /tmp/oir-panel-e2e.png（harness 默认路径，本次复跑已刷新）
- ui stage 注记：t09 try integration 已跑默认 gate + ui stage 全绿（890 tests），ui stage 的 `Some(222_002)` 字面量分隔符要求见下条 t09 注记。
- t09 字面量注记（实测）：ui.rs 测试内 `Some(222_002)` 的下划线分隔符不可删——revert 为 `Some(222002)` 后 `bash scripts/check.sh ui` 报 `error: long literal lacking separators --> apps/oir/src/client/cli/ui.rs:263:35 ... help: consider: 222_002 ... -D clippy::unreadable-literal implied by -D warnings; error: could not compile oir (lib test)`。原因：该测试只在 `--features ui` 下编译，默认 clippy stage 看不见它；ui stage 用 `cargo clippy -p oir --all-targets --features ui -- -D warnings`，plain literal 必挂，故保留该一字分隔符，属实测必需。

各任务 landed commit 与最新 evidence log（每任务一行，指向 /tmp/relay/oir-196/evidence/ 下该任务最新一跑的 log）：

| 任务 | landed commit | evidence log |
|---|---|---|
| t01 | 129b4e42a429 | t01-1798692841431.log（rework 第 2 轮，最新） |
| t02 | 127f42e9ff70 | t02-1798692705396.log |
| t03 | 123902a73846 | t03-1798693411255.log |
| t04 | 128acc81bb0a | t04-1798693886811.log |
| t05 | 12fa411b757c | t05-1798694900325.log |
| t06 | 1281b9c6d763 | t06-1798695877900.log |
| t07 | 123e8ce1a60f | t07-1798696702409.log |
| t08 | 12b5944e62bc | t08-1798697455955.log |
| t09 | 12a464657ce4b8 | t09-1798700225085.log |
| t10 | 125fdd275ca778 | t10-1798701380717.log |
| t11 | 12a7e0cb3e12 | — |
| t12 | 124d16424905c0 | t12-1798708194867.log（最新） |

evidence line（汇总）：final head 124d16424905c06c8f3c857d77466112f888eac6f8ad09f54ff60467fa8188e76c（t12/t13 最终 head，t13 仅文档/测试收尾），full default gate green（fmt/clippy/test 890/lite/features/guardrail/lint/lines300/boundary/panel），nsh 87，e2e E2E PASS 29 steps，截图 /tmp/oir-panel-e2e.png，ui stage green（t09 integration，890 tests）；逐任务证据见上表，另有各任务 -done.txt 于同一 evidence 目录。

文档对账注记（t08 按 reviewer 累积 should-fix 逐条落实，不改写历史结论）：(1) Icon 计数——t02 落地 7 个图标含 externalLink，§2.2「6 个不增不减」标注为已接受的被取代不变量，§2.2 延后项「超过 7 个」改为「超过已落地 7 个」，§2.3 补落地可选 tint prop 与恰 7 项断言。(2) linkActionFor 分类——明文 http:// 与裸相对路径 foo/bar 均 reject（fallthrough 默认规则；capability 只授 https），§1.4 例 3 措辞由「非 http(s)」改为「非 https」、例 5 补裸相对路径，单测面同步。(3) 过期句——§2.2 延后 bullet 改为 TextView 原生渲染 + 高亮路线 B（t07 定版）；snarkdown 行限定为 JS 层 HTML 字符串无渲染出口（TextView 原生入口为例外）；D5 的卡面/顶栏去 cost 与控件 icon 化归属更正为布局任务 t04。(4) §4 状态逐项回写：已烧掉的 spike（Icon tint class、ContextMenu 整卡+左键共存、NSH bundling 依赖 moot、Text 嵌套 onPress moot）与仍 open 的 Jun 决定及其已落地默认（TextView +4.2MB 已进入构建、openUrl 未授予 report-only、卡面 meta 行已删、菜单 nav-only、动作钮保留文字）分别标在第 1-6 项。(5) §1.4/§2.4 与最终落地（路线 B、toneClasses、links=report、html/images=false）复核一致，除 (2) 的分类措辞外无其他矛盾。
注（t11，历史）：t11 时点本节数字为 rust 890、nsh 86、e2e 28 steps（在 t10 landed head 上复跑刷新，取代 t08/t10 的历史数字，t08 的 87/22 与旧截图路径不再现行）；t09 为 Jun 批准的 final-review should-fix 轮（try integration），t10 落地 Jun 2026-12-31 反馈（信息密度紧凑、子代理 tab、右键菜单删除），5 项默认决定均经 Jun 2026-12-31 确认（见 §4 各项状态）。现行数字见正文与 t12/t13 注。
注（t12）：final-review 修复（tab 步骤改为 settle+独有内容断言+root refetch CDP 观测、菜单-absent 真开右键、eventCount 删除、jobs 单请求、spawn 折叠）后复跑更新计数：nsh 87（新增 loadSessionDetail rootSessionId 单测，86→87）、e2e 29 steps（新增 root refetch 观测步，28→29；STEP 25 ROOT REFETCH、STEP 23 TAB PAIR 结构行见复跑日志）、rust 仍 890；计数已移入正文，t11 的 86/28 留作 t11 时点历史记录。
注（t13）：final-review @124d1642 的 3 条 should-fix 收尾（菜单-absent 改为右键后立即断言→Escape 清理→Shift+F10 再断言→Escape 清理，不增步数；删除已无调用的 Sheet 内中心点 helper，§3.4 补充同步为 tabPair/settleTabPair；本节标题/计数/landed 表/evidence line 更新到 t12/t13 最终 head），复跑计数不变：rust 890、nsh 87、e2e 29 steps。

## 附：实测环境与命令（可复现）

- 环境：nsh 0.11.1 (9b9260c)，本机 PATH；实验副本 /tmp/oir196-exp/panel（apps/panel 全量复制）。
- 基线命令在副本执行：nsh check、nsh package --target web -o /tmp/oir196-exp/out-TAG --name out、临时探针 *.test.ts 后 nsh test（探针文件用后删除，未进挂载点）。
- 产物数据：tinydep 45.8 KB raw / 14 KB gz；marked 109.4 KB raw / 34 KB gz；mdast 栈 101.1 KB raw / 30 KB gz（均为 app js，对比基准为同一副本同一 App 的增量替换）。
- TextView 产物数据（复核轮，同一 panel 对比）：基线 app.js 45.7 KB raw / 14 KB gz、主 wasm 4.6 MB、整包 6.3 MB；加一行 TextView 用法后 app.js 仍 45.7 KB、主 wasm 7.3 MB、新增 nsh-math wasm 1.5 MB、整包 10.5 MB。
- 关键源码证据路径（实验副本内）：node_modules/marked/lib/marked.esm.js（document/eval 计数 0）、node_modules/decode-named-character-reference/index.dom.js 与 package.json exports.browser 字段、.nsh/types/nsh/base.d.ts（Button/Collapsible/ContextMenu/MenuItem/Sheet/TextView 等 props；TextView 全套在约 2390-2664 与 5791-5861 行、MarkdownOptions 在约 1503 行，行号以生成文件为准）。
- 挂载点复核：git status 期望仅 docs/design/panel-ui.md（本任务）；禁止在挂载点留 node_modules 软链、.nsh 构建产物。TextView 路线零新依赖、无依赖刷新步骤；仅第 4 节第 2 项 (A) 获批时 t03 才有 apps/panel/nsh.json 预期改动。
- marked 备选探针复现（本轮重新生成并运行，非沿用旧记录）：在 /tmp 副本中写入下述临时测试到 src/lib/mdprobe.test.ts 后跑 nsh test，与 TextView 探针同批合并运行结果 50/50 通过，日志行 MARKEDPROBE heading,space,paragraph,space,list（与本文证据 2 的引用一致）。此后探针文件已从 /tmp 副本删除；本附录存档源码以便独立复核证据 2，无需首轮实验文件。

探针源码（mdprobe.test.ts 存档版）：

import { test, expect } from "nsh/test";
import { marked } from "marked";
test("marked lexer probe in nsh runtime", () => {
  const toks = marked.lexer("# Hi\n\n**b**\n\n- a\n");
  console.log("MARKEDPROBE " + toks.map((t) => t.type).join(","));
  expect(toks[0].type).toBe("heading");
});

- TextView 探针关键日志行（复核轮 /tmp 副本，nsh test 与 web CDP 各一份，要点照录）：TVBLOCKS heading,paragraph,list,blockquote,codeBlock,rule,table；TVSTREAM paragraph inline=text,strong；TVLINK 的四个 url 依次为 https://example.com、javascript:alert(1)、/path、#sec；web 侧 BUBBLE SPAN color=rgb(37, 41, 37)；AFTERCLICK oklink 的 CLICKED:REPORT:https://example.com、badlink 的 CLICKED:REPORT:javascript:alert(1)、openlink 点击后 location 不变且控制台报 openUrl 未被授予（原文见证据 5(d)）。截图存于 /tmp 副本的 tv-shot.png（未入库，结论以日志与本文描述为准）。
