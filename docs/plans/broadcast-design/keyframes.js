// The key frames' sample data and layouts; keyframes.html styles them. Open
// keyframes.html#<frame>, one of FRAMES below. Grey `.video` blocks mark
// where video plays: camera shots OBS lays under the overlay, or team feeds
// the overlay page plays itself (labelled 「队伍画面」).

const P = 'ABCDEFGHIJKLM'.split('');

const LABELS = {
  zh: {
    rank: '排名',
    team: '队伍',
    solved: '题数',
    penalty: '罚时',
    latest: '最新提交',
    afterFreeze: '封榜后的提交',
    frozenSince: '封榜 16:00',
    left: '剩余',
    paused: '已暂停',
    toFreeze: '距封榜',
    frozenBar: '封榜中 · 结果在颁奖典礼揭晓',
    notice: '公告',
    noticeText: 'E 题样例 2 输出末尾的空格不影响评测',
    title: 'THUPC 2027 决赛',
    verdict: {
      judging: '评测中',
      ok: '通过',
      first: '首个通过',
      no: '答案错误',
      tle: '运行超时',
      wait: '已提交',
    },
  },
  en: {
    rank: 'Rank',
    team: 'Team',
    solved: 'Solved',
    penalty: 'Time',
    latest: 'Latest runs',
    afterFreeze: 'Runs after the freeze',
    frozenSince: 'Frozen 16:00',
    left: 'Left',
    paused: 'Paused',
    toFreeze: 'Freeze in',
    frozenBar: 'Frozen · results at the ceremony',
    notice: 'Notice',
    noticeText: 'Trailing spaces in sample 2 of E do not affect judging',
    title: 'THUPC 2027 Finals',
    verdict: {
      judging: 'Judging',
      ok: 'Accepted',
      first: 'First solve',
      no: 'Wrong answer',
      tle: 'Time limit',
      wait: 'Submitted',
    },
  },
};

// [full name, short name, English short name]: the longest real-style
// names, so every layout is checked against them.
const SCHOOLS = [
  ['清华大学', '清华', 'Tsinghua'],
  ['北京大学', '北大', 'PKU'],
  ['上海交通大学', '上交', 'SJTU'],
  ['中国科学技术大学', '中科大', 'USTC'],
  ['哈尔滨工业大学（深圳）', '哈工深', 'HIT-SZ'],
  ['北京航空航天大学', '北航', 'BUAA'],
  ['浙江大学', '浙大', 'ZJU'],
  ['南京大学', '南大', 'NJU'],
  ['香港中文大学（深圳）', '港中深', 'CUHK-SZ'],
  ['电子科技大学', '电子科大', 'UESTC'],
  ['华中科技大学', '华科', 'HUST'],
  ['中国人民大学', '人大', 'RUC'],
];
// [name, short name, members]
const TEAMS = [
  ['炸鸡块不加辣', '炸鸡块', '张子涵 / 李沐阳 / 王思远'],
  ['Accepted on First Try', 'AoFT', 'Chen Yuxuan / Liu Haoran / Zhou Yifan'],
  ['我们都是红太阳', '红太阳', '赵一鸣 / 孙嘉怡 / 周天宇'],
  ['今天也要AC', '要AC', '吴昊天 / 郑雨桐 / 冯子墨'],
  ['三个臭皮匠顶个诸葛亮队', '臭皮匠', '陈欣怡 / 杨浩然 / 黄梓轩'],
  ['Segment Tree Beats', 'STB', 'Lin Zihan / Xu Mingyu / He Ruoxi'],
  ['睡醒再说', '睡醒', '徐子豪 / 马语桐 / 朱一航'],
  ['不开O2不改名', '不开O2', '胡宇轩 / 郭思琪 / 何俊杰'],
  ['暴力出奇迹', '暴力', '高子轩 / 林诗涵 / 罗浩宇'],
  ['QwQ', 'QwQ', '梁晨曦 / 宋雨萱 / 谢明哲'],
  ['小绿瓶', '小绿瓶', '韩天佑 / 唐梓萱 / 曹宇航'],
  ['你说得对但是', '但是', '许嘉豪 / 邓欣妍 / 冯博文'],
];

// A cell: '' untried, 'F' first to solve, '+' / '+N' solved after N
// rejected, '-N' N rejected, '?N' N submitted after the freeze (pending).
const LIVE = [
  ['+', '+1', 'F', '+', '+', '', '+2', '+', 'F', '-1', '+', '', '+'],
  ['F', '+', '+', '+3', '+', '-2', '+', '+', '+', '', 'F', '', '+'],
  ['+', '+', '+1', '+', 'F', '', '+', '+1', '+', '-3', '+', '', ''],
  ['+', '+2', '+', '+', '+', '', '+', '+', '+', '', '+', '-1', ''],
  ['+', '+', '+', '+1', '+', '', '+', 'F', '-4', '', '+', '', ''],
  ['+1', '+', '+', '+', '+', '', '+', '+', '', '', '+', '', '-2'],
  ['+', '+', '+', '+', '+3', '', '+', '+', '', '-1', '', '', ''],
  ['+', '+', '+1', '+', '+', '', '+', '', '', '', '+', '', ''],
  ['+', '+', '+', '+', '+', '', '+1', '-2', '', '', '', '', ''],
  ['+', '+2', '+', '+', '', '', '+', '+', '', '', '', '', ''],
  ['+', '+', '+', '-5', '+', '', '+', '', '', '', '', '', ''],
  ['+', '+', '+', '+', '', '', '+', '', '-1', '', '', '', ''],
];
// The same board frozen: how many tries each cell had after the freeze.
// A frozen cell is `?k`, or `-N?k` when N tries were rejected before it.
const PENDING = {
  0: { 9: 1 },
  1: { 5: 2, 9: 1 },
  3: { 5: 1, 9: 3 },
  4: { 8: 1, 12: 1 },
  5: { 9: 1 },
  6: { 8: 2, 9: 1 },
  7: { 5: 1, 9: 2 },
  8: { 7: 2, 8: 1, 12: 1 },
  9: { 11: 1 },
  10: { 10: 1 },
  11: { 5: 1, 9: 1 },
};
const FROZEN = LIVE.map((row, i) =>
  row.map((c, j) => {
    const k = PENDING[i]?.[j];
    if (!k) return c;
    return c.startsWith('-') ? `${c}?${k}` : `?${k}`;
  }),
);
const PENS = [
  1187, 1342, 1105, 1276, 1398, 1460, 1013, 1122, 1201, 1356, 1477, 1508,
];

const kindOf = (c) =>
  c.includes('?')
    ? 'wait'
    : c === 'F'
      ? 'first'
      : c.startsWith('+')
        ? 'ok'
        : c.startsWith('-')
          ? 'no'
          : '';
// A board cell shows only the tries after the freeze; the team card shows
// both counts.
const signOf = (c) =>
  c === 'F'
    ? '+'
    : c.includes('?')
      ? `?${c.split('?')[1]}`
      : c.replace('-', '−');
const cardSignOf = (c) =>
  c === 'F' ? '+' : c.replace('-', '−').replace('?', ' ?');
const cell = (c, extra = '') =>
  c === ''
    ? '<div></div>'
    : `<div class="cell ${kindOf(c)} ${extra}">${signOf(c)}</div>`;
const solvedOf = (r) =>
  r.filter((c) => kindOf(c) === 'ok' || kindOf(c) === 'first').length;

const bar = (L, mode = 'live') => {
  const clock =
    mode === 'paused'
      ? `<span class="lbl">${L.paused}</span>3:42:17`
      : `<span class="lbl">${L.left}</span>${mode === 'frozen' ? '0:47:52' : '1:17:43'}`;
  const freeze =
    mode === 'frozen'
      ? `<div class="freeze on">${L.frozenBar}</div>`
      : mode === 'paused'
        ? ''
        : `<div class="freeze">${L.toFreeze} <b>17:43</b></div>`;
  return `<div class="panel bar"><div class="brand">${L.title}</div><div class="clock">${clock}</div>${freeze}<div class="news"><span class="tag">${L.notice}</span>${L.noticeText}</div></div>`;
};

// rows: [rank, schoolIndex, teamIndex, cells, penalty, extra class]
const boardOf = (
  L,
  rows,
  { frozen = false, lang = 'zh', revealAt = null } = {},
) => {
  const body = rows
    .map(([rank, s, t, cells, pen, cls = ''], i) => {
      const school = lang === 'en' ? SCHOOLS[s][2] : SCHOOLS[s][1];
      return `<div class="row ${cls}"><div class="rank">${rank}</div><div class="team"><span class="school">${school}</span><span class="name">${TEAMS[t][0]}</span></div><div class="num">${solvedOf(cells)}</div><div class="pen">${pen}</div>${cells
        .map((c, j) =>
          cell(
            c,
            revealAt && revealAt[0] === i && revealAt[1] === j ? 'reveal' : '',
          ),
        )
        .join('')}</div>`;
    })
    .join('');
  return `<div class="panel board"><div class="head"><div>${L.rank}</div><div class="t">${L.team}${frozen ? `<span class="frozen">${L.frozenSince}</span>` : ''}</div><div>${L.solved}</div><div>${L.penalty}</div>${P.map((p) => `<div>${p}</div>`).join('')}</div>${body}</div>`;
};
const topRows = (grid) =>
  grid.map((cells, i) => [
    i + 1,
    i % 12,
    i % 12,
    cells,
    PENS[i],
    i === 3 ? 'medal-gold' : i === 11 ? 'medal-silver' : '',
  ]);

const TICKER = {
  live: [
    [0, 'J', 'judging'],
    [1, 'F', 'no'],
    [2, 'J', 'ok'],
    [9, 'D', 'tle'],
    [4, 'H', 'first'],
    [5, 'M', 'no'],
    [6, 'E', 'ok'],
    [11, 'C', 'ok'],
  ],
  frozen: [
    [11, 'J', 'wait'],
    [0, 'L', 'wait'],
    [9, 'D', 'wait'],
    [2, 'J', 'wait'],
    [3, 'F', 'wait'],
    [5, 'M', 'wait'],
    [6, 'J', 'wait'],
    [7, 'I', 'wait'],
  ],
};
// The ticker names a team by its school's and its own short names (roster
// fields), so a row never truncates.
const ticker = (L, frozen, lang = 'zh') =>
  `<div class="panel ticker"><div class="head">${frozen ? L.afterFreeze : L.latest}</div>${TICKER[
    frozen ? 'frozen' : 'live'
  ]
    .map(([t, p, k]) => {
      const cls = k === 'tle' ? 'no' : k === 'judging' ? '' : k;
      const school = lang === 'en' ? SCHOOLS[t][2] : SCHOOLS[t][1];
      return `<div class="item ${k}"><div class="cell ${cls}">${p}</div><div class="who">${school} ${TEAMS[t][1]}</div><div class="what ${k === 'ok' || k === 'first' ? 'ok' : ''}">${L.verdict[k]}</div></div>`;
    })
    .join('')}</div>`;

const video = (x, y, w, h, label) =>
  `<div class="video" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px">${label}</div>`;
const FULL = (label) => `<div class="video" style="inset:0">${label}</div>`;
const pip = video(1376, 632, 480, 270, '主持人画中画（OBS）');

// The team card. The name bar under the team's video carries its name and
// school, so the card does not repeat them. Its cells use the board's
// encoding with the problem's letter in front; frozen, a cell shows the
// tries rejected before the freeze and the tries after it.
const card = (
  t,
  { top = 342, height = 578, frozen = false, rank = 5 } = {},
) => {
  const cells = (frozen ? FROZEN : LIVE)[t];
  return `<div class="panel card" style="top:${top}px;height:${height}px"><div class="members">${TEAMS[t][2]}</div>
    <div class="stand"><div><div class="big">${rank}</div><div class="lbl">排名</div></div><div><div class="big">${solvedOf(cells)}</div><div class="lbl">题数</div></div><div><div class="big">${PENS[t]}</div><div class="lbl">罚时</div></div></div>
    <div class="probs${frozen ? ' wide' : ''}">${cells.map((c, j) => `<div class="cell ${kindOf(c)}">${P[j]}${c === '' ? '' : cardSignOf(c)}</div>`).join('')}</div>
    <div class="runs">${
      frozen
        ? '<div><span class="cell wait">I</span>已提交 · 第 5 次 · 252 分钟</div><div><span class="cell no">I</span>答案错误 · 第 4 次 · 159 分钟</div><div><span class="cell wait">M</span>已提交 · 第 1 次 · 247 分钟</div>'
        : '<div><span class="cell first">H</span>首个通过 · 第 1 次 · 167 分钟</div><div><span class="cell no">I</span>答案错误 · 第 4 次 · 159 分钟</div>'
    }</div></div>`;
};
const namebar = (x, y, w, t, s, rank) =>
  `<div class="namebar" style="left:${x}px;top:${y}px;width:${w}px">${rank ? `<span class="rk">${rank}</span>` : ''}<span class="n">${TEAMS[t][0]}</span><span class="s">${SCHOOLS[s][0]}</span></div>`;

const SPLIT = [
  [170, 48, 1, 0, 0],
  [968, 48, 2, 1, 1],
  [170, 504, 3, 2, 2],
  [968, 504, 4, 3, 3],
];

const zh = LABELS.zh;

const ceremony = ({ at, cell: revealCell = null, revealed, medal = false }) => {
  const rows = topRows(FROZEN)
    .slice(0, 10)
    .map((r, i) => {
      const done = medal ? i >= at : i > revealed;
      const cells = done ? LIVE[i] : r[3];
      const cls = i === at ? (medal ? 'featured gold' : 'featured') : r[5];
      return [r[0], r[1], r[2], cells, r[4], cls];
    });
  const t = rows[at][2];
  const band = medal
    ? `<div class="panel moment"><div class="glyph gold">金</div><div class="body"><div class="kicker">金牌 · 第 ${at + 1} 名 · ${solvedOf(LIVE[at])} 题 · 罚时 ${PENS[at]}</div><div class="head">${TEAMS[t][0]}</div><div class="sub">${SCHOOLS[t][0]} · ${TEAMS[t][2]}</div></div></div>`
    : `<div class="panel moment"><div class="glyph">${at + 1}</div><div class="body"><div class="kicker">正在揭晓 · 第 ${at + 1} 名 · J 题待揭晓</div><div class="head">${TEAMS[t][0]}</div><div class="sub">${SCHOOLS[t][0]}</div></div></div>`;
  return (
    FULL('颁奖大厅舞台机位（OBS）') +
    `<div class="panel cer-head"><div class="k">颁奖典礼</div><div class="s">从第 200 名起揭晓 · 已揭晓至第 ${(medal ? at : revealed) + 2} 名</div></div>` +
    boardOf(zh, rows, {
      frozen: true,
      revealAt: revealCell === null ? null : [at, revealCell],
    }).replace(
      'class="panel board"',
      'class="panel board" style="left:320px;top:112px"',
    ) +
    band
  );
};
const FRAMES = {
  main: () =>
    FULL('大厅机位（OBS）') +
    boardOf(zh, topRows(LIVE)) +
    ticker(zh, false) +
    pip +
    bar(zh),
  'main-en': () =>
    FULL('Hall camera (OBS)') +
    boardOf(LABELS.en, topRows(LIVE), { lang: 'en' }) +
    ticker(LABELS.en, false, 'en') +
    video(1376, 632, 480, 270, 'MC picture-in-picture (OBS)') +
    bar(LABELS.en),
  frozen: () =>
    FULL('大厅机位（OBS）') +
    boardOf(zh, topRows(FROZEN), { frozen: true }) +
    ticker(zh, true) +
    pip +
    bar(zh, 'frozen'),
  // The rows around a featured team deep in the board, across the bronze
  // line: three-digit ranks.
  around: () => {
    const rows = [];
    for (let i = 0; i < 12; i++) {
      const rank = 114 + i;
      // No first solves this deep in the board.
      const cells = LIVE[i % 12].map((c, j) =>
        j > 3 - (i >> 2) ? (c.startsWith('-') ? c : '') : c === 'F' ? '+' : c,
      );
      rows.push([
        rank,
        (i * 5) % 12,
        (i * 7) % 12,
        cells,
        600 + i * 37,
        rank === 120 ? 'featured' : rank === 117 ? 'medal-bronze' : '',
      ]);
    }
    return (
      FULL('大厅机位（OBS）') +
      boardOf(zh, rows) +
      ticker(zh, false) +
      pip +
      bar(zh)
    );
  },
  focus: () =>
    video(64, 48, 1280, 720, '队伍画面：选手屏幕 1920×1080 @ 5 fps') +
    video(1376, 48, 480, 270, '队伍画面：选手摄像头') +
    namebar(64, 784, 1280, 4, 4) +
    card(4) +
    bar(zh),
  // From the freeze to the reveal no screen is on air: the webcam takes the
  // screen's place, and the card shows no pending result.
  'focus-frozen': () =>
    video(64, 48, 1280, 720, '队伍画面：选手摄像头（封榜后不播屏幕）') +
    namebar(64, 784, 1280, 4, 4) +
    card(4, { top: 48, height: 872, frozen: true }) +
    bar(zh, 'frozen'),
  split: () =>
    SPLIT.map(
      ([x, y, r, t, s]) =>
        video(x, y, 782, 440, '队伍画面：选手屏幕') +
        namebar(x, y + 384, 782, t, s, r),
    ).join('') + bar(zh),
  'split-frozen': () =>
    SPLIT.map(
      ([x, y, r, t, s]) =>
        video(x, y, 782, 440, '队伍画面：选手摄像头') +
        namebar(x, y + 384, 782, t, s, r),
    ).join('') + bar(zh, 'frozen'),
  'lower-third': () =>
    FULL('演播室机位（OBS）') +
    '<div class="panel l3"><div class="bar-b"></div><div class="txt"><div class="n">王建国</div><div class="r">命题人 · E 题「回文划分」</div></div></div>' +
    bar(zh),
  'first-solve': () =>
    FULL('大厅机位（OBS）') +
    '<div class="scrim"></div>' +
    `<div class="panel fs"><div class="letter">H</div><div class="body"><div class="kicker">首个通过 · 第 167 分钟</div><div class="head">${TEAMS[4][0]}</div><div class="sub">${SCHOOLS[4][0]} · 第 1 次提交</div></div></div>` +
    bar(zh),
  paused: () =>
    FULL('大厅机位（OBS）') +
    '<div class="scrim"></div>' +
    '<div class="panel fs"><div class="letter hold">停</div><div class="body"><div class="kicker">机房 B 网络故障</div><div class="head">比赛暂停</div><div class="sub">恢复后比赛时间与封榜时间一同顺延</div></div></div>' +
    bar(zh, 'paused'),
  preshow: () =>
    FULL('会场机位（OBS）') +
    '<div class="panel pre"><div class="h">THUPC 2027 决赛</div><div class="c"><span>距开赛</span>12:30</div><div class="r">200 支队伍 · 13 道题 · 5 小时 · 最后 1 小时封榜</div></div>',
  studio: () =>
    FULL('演播室机位（OBS）') +
    `<div class="panel strip"><div class="t">${zh.rank}</div>${[0, 1, 2, 3, 4]
      .map(
        (i) =>
          `<div class="e"><b>${i + 1}</b>${SCHOOLS[i][1]} ${TEAMS[i][1]}<span>${solvedOf(LIVE[i])} 题</span></div>`,
      )
      .join('')}</div>` +
    '<div class="panel l3"><div class="bar-b"></div><div class="txt"><div class="n">李晓明</div><div class="r">解说 · 清华大学算法协会</div></div></div>' +
    bar(zh),
  // The ceremony: the frozen board revealed from the bottom up, ten rows so
  // the band under it can name the team being resolved in large type. The
  // row being resolved is featured, and the cell about to turn is outlined.
  resolver: () => ceremony({ at: 7, cell: 9, revealed: 7 }),
  // A medal moment never hides the board: the band names the medallist and
  // their row on the board turns to the medal's colour.
  medal: () => ceremony({ at: 2, revealed: 2, medal: true }),
  stats: () => {
    const rows = P.map((p, i) => {
      const solved = [192, 171, 160, 133, 118, 4, 104, 71, 39, 12, 88, 0, 21][
        i
      ];
      const tried = [
        198, 190, 181, 172, 160, 55, 150, 120, 98, 60, 130, 14, 70,
      ][i];
      const first = solved ? `${SCHOOLS[i % 12][1]} ${TEAMS[i % 12][0]}` : '—';
      const at = solved
        ? [6, 11, 19, 25, 31, 241, 44, 167, 120, 198, 52, '', 160][i]
        : '';
      return `<div class="row"><div class="l">${p}</div><div class="ratio"><i style="width:${(100 * solved) / 200}%"></i></div><div class="c">${solved}</div><div class="c">${tried}</div><div class="f">${first}</div><div class="c">${at}</div></div>`;
    }).join('');
    return (
      video(1276, 48, 580, 326, '解说机位（OBS）') +
      `<div class="panel stats"><div class="head"><div></div><div>通过队伍（共 200 队）</div><div class="c">通过</div><div class="c">尝试</div><div>首个通过</div><div class="c">分钟</div></div>${rows}</div>` +
      bar(zh)
    );
  },
  hold: () =>
    '<div class="hold"><div class="h">马上回来</div><div class="c">剩余 1:17:43</div></div>',
};
window.FRAMES = Object.keys(FRAMES);

const render = () => {
  const frame = FRAMES[location.hash.slice(1)] ?? FRAMES.main;
  document.documentElement.lang = location.hash.endsWith('-en')
    ? 'en'
    : 'zh-CN';
  const holder = document.createElement('div');
  holder.innerHTML = frame();
  document.body.replaceChildren(...holder.childNodes);
};
window.addEventListener('hashchange', render);
render();
