"""Clash Verge 流量观察器。只读访问本地 Mihomo，Python 3.10+，无第三方依赖。"""
from __future__ import annotations

import ctypes as C
import datetime as dt
import http.client
import ipaddress
import json
import os
from pathlib import Path
import re
import socket
import sqlite3
import struct
import time
import sys
from collections import Counter
from profiles import BrowserProfiles, browser_exe, display_label, is_browser
from preferences import read_settings, write_settings, WakeEvent
from tray import Tray

ICON = Path(__file__).resolve().with_name('icon.ico')

UNKNOWN = "未识别"
PROXY_TYPES = {
    'anytls','vmess','vless','trojan','ss','ssr','shadowsocks','shadowsocksr',
    'snell','socks5','http','https','hysteria','hysteria2','wireguard','tuic',
    'ssh','mieru','masque','trusttunnel','sudoku','shadowquic','tailscale',
}
def route(chains, types):
    """Mihomo orders the actual outbound first, followed by groups."""
    if not chains:
        return '未知'
    name = chains[0]
    kind = types.get(name, name if name in ('DIRECT','REJECT','REJECT-DROP','PASS','COMPATIBLE') else '')
    kind = kind.lower().replace('-', '')
    if kind == 'direct':
        return '直连'
    if kind in ('reject', 'rejectdrop', 'pass', 'compatible'):
        return '其他'
    return '代理' if kind in PROXY_TYPES else '未知'


def normalize_ip(raw):
    if raw == '127.0.0.1' or raw == '::1':
        return raw
    try:
        address = ipaddress.ip_address(raw)
        return str(getattr(address, 'ipv4_mapped', None) or address)
    except ValueError:
        return ''


def endpoint(md):
    try:
        source = normalize_ip(md.get('sourceIP'))
        inbound = normalize_ip(md.get('inboundIP'))
        if not (source and inbound and ipaddress.ip_address(source).is_loopback
                and ipaddress.ip_address(inbound).is_loopback
                and md.get('network','tcp').lower() == 'tcp'):
            return None
        return (source, int(md['sourcePort']), inbound, int(md['inboundPort']))
    except (KeyError, ValueError, TypeError):
        return None


class WindowsOwners:
    """Resolve client-side TCP sockets without reading process command lines."""
    def __init__(self):
        from ctypes import wintypes as W
        ip = C.WinDLL('iphlpapi', use_last_error=True)
        kernel = C.WinDLL('kernel32', use_last_error=True)
        self.table = ip.GetExtendedTcpTable
        self.table.argtypes = [C.c_void_p, C.POINTER(W.DWORD), W.BOOL, W.DWORD, C.c_int, W.DWORD]
        self.table.restype = W.DWORD
        self.op = kernel.OpenProcess
        self.op.argtypes = [W.DWORD, W.BOOL, W.DWORD]
        self.op.restype = W.HANDLE
        self.name = kernel.QueryFullProcessImageNameW
        self.name.argtypes = [W.HANDLE,W.DWORD,W.LPWSTR,C.POINTER(W.DWORD)]
        self.name.restype = W.BOOL
        self.close = kernel.CloseHandle
        self.close.argtypes = [W.HANDLE]
        self.close.restype = W.BOOL
        self.profiles = BrowserProfiles()
        self.sizes = {2:16384, 23:16384}

    def image_name(self, pid):
        handle = self.op(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle:
            return ''
        try:
            size = C.c_ulong(32768)
            buf = C.create_unicode_buffer(size.value)
            if self.name(handle, 0, buf, C.byref(size)):
                return Path(buf.value).name
        finally:
            self.close(handle)
        return ''

    def lookup(self, wanted, split=True):
        if not wanted:
            return {}
        result, names = {}, {}
        local_ports = {k[1] for k in wanted}
        for family in (2, 23):
            sz = C.c_ulong(self.sizes[family])
            for _ in range(3):
                buf = C.create_string_buffer(sz.value)
                code = self.table(buf, C.byref(sz), False, family, 5, 0)  # TCP_TABLE_OWNER_PID_ALL
                if code != 122:
                    break
                self.sizes[family] = sz.value + 4096
                sz.value = self.sizes[family]
            if code != 0:
                continue
            count = struct.unpack_from('<I',buf)[0]
            for i in range(count):
                if family == 2:
                    state, src, sp, dst, dp, pid = struct.unpack_from('<I4sI4sII',buf,4+24*i)
                else:
                    src, _, sp, dst, _, dp, state, pid = struct.unpack_from('<16sII16sIIII',buf,4+56*i)
                sp = socket.ntohs(sp & 65535)
                if sp not in local_ports or not pid or state not in (5,6,7,8,9,10):
                    continue
                key = (normalize_ip(src), sp, normalize_ip(dst), socket.ntohs(dp & 65535))
                if key in wanted:
                    if pid not in names:
                        image = self.image_name(pid)
                        names[pid] = self.profiles.label(pid,image) if split else image
                    if names[pid]:
                        result[key] = names[pid]
        return result


def add(rows, key, up, down):
    item = rows.setdefault(key, [0,0])
    item[0] += up
    item[1] += down


def merge(rows, more):
    for k, (up,down) in more.items():
        add(rows,k,up,down)


def totals(rows):
    return (sum(v[0] for v in rows.values()), sum(v[1] for v in rows.values()))


def identity(x):
    return (x['id'],x.get('start'))


def process_name(md):
    proc = md.get('process') or md.get('processPath') or ''
    return re.split(r'[\\/]',proc)[-1].strip()[:260]


def destination(md):
    raw = md.get('host') or md.get('sniffHost') or md.get('destinationIP') or ''
    # Mihomo supplies a host, never retain a URL path, user info or query.
    raw = re.sub(r'^[a-zA-Z][a-zA-Z0-9+.-]*://', '', raw)
    raw = re.split(r'[/\\?#\s]',raw)[0].rsplit('@',1)[-1].lower().rstrip('.')
    return raw[:255] or '域名未知'


class CounterEngine:
    def __init__(self):
        self.previous = {}
        self.last = None
        self.split = True

    def split_mode(self, enabled):
        if enabled != self.split:
            self.split = enabled
            # Recheck socket ownership without restarting the byte counters.
            for k,(up,down,app) in self.previous.items():
                if is_browser(browser_exe(app)):
                    self.previous[k] = up,down,UNKNOWN

    def needed(self, payload):
        wanted = set()
        for x in payload.get('connections') or ():
            prev = self.previous.get(identity(x))
            md = x.get('metadata') or {}
            name = process_name(md)
            if (prev and prev[2] != UNKNOWN) or (name and not (self.split and is_browser(name))):
                continue
            k = endpoint(md)
            if k:
                wanted.add(k)
        return wanted

    def step(self, payload, types, owners):
        now = (int(payload['uploadTotal']),int(payload['downloadTotal']))
        reset = self.last is None or any(a<b for a,b in zip(now,self.last))
        changes = (0,0) if reset else tuple(a-b for a,b in zip(now,self.last))
        previous = {} if reset else self.previous
        live, delta, current = {}, {}, {}
        for x in payload.get('connections') or ():
            ident = identity(x)
            if ident in current:
                continue
            md = x.get('metadata') or {}
            up,down = int(x['upload']),int(x['download'])
            prev = previous.get(ident)
            app = process_name(md)
            if not app or (self.split and is_browser(app)):
                cached = prev[2] if prev and prev[2]!=UNKNOWN else ''
                match = owners.get(endpoint(md)) or cached
                if match and (not app or browser_exe(match).casefold()==app.casefold()):
                    app = match
            app = app or UNKNOWN
            if not self.split:
                app = browser_exe(app)
            key = (route(x.get('chains'),types),app,destination(md))
            current[ident] = (up,down,app)
            add(live,key,up,down)
            if not reset:
                du,dd = (up-prev[0],down-prev[1]) if prev else (up,down)
                if du>=0 and dd>=0 and (du or dd):
                    add(delta,key,du,dd)
        self.previous, self.last = current, now
        return live,delta,changes


class LocalClash:
    def __init__(self):
        root = Path(os.environ['APPDATA'])/'io.github.clash-verge-rev.clash-verge-rev'
        self.path = root/'clash-verge.yaml'
        self.http = None
        self.stamp = None
        self.types = {}
        self.refresh = 0
        self.headers = {}

    def close(self):
        if self.http:
            self.http.close()
        self.http = None

    def connect(self):
        stamp = self.path.stat().st_mtime_ns
        if self.http and self.stamp == stamp:
            return
        self.close()
        cfg = self.path.read_text(encoding='utf-8-sig')
        def field(name):
            m = re.search(r'^'+name+r':[ \t]*(.*)$',cfg,re.M)
            raw = m[1].strip() if m else ''
            if raw.startswith('"'):
                return json.JSONDecoder().raw_decode(raw)[0]
            if raw.startswith("'"):
                val = re.match(r"'((?:[^']|'')*)'", raw)
                if val:
                    return val[1].replace("''","'")
            return re.split(r'[ \t]+#',raw)[0].strip()
        addr = field('external-controller')
        m = re.fullmatch(r'(?:127\.0\.0\.1|localhost|0\.0\.0\.0|\[::1\]|\[::\]):(\d+)',addr)
        if not m:
            raise ValueError('未找到本机控制端口')
        secret = field('secret')
        self.headers = {'Authorization':'Bearer '+secret} if secret else {}
        host = '::1' if addr.startswith('[') else '127.0.0.1'
        self.http = http.client.HTTPConnection(host,int(m[1]),timeout=2.0)
        self.refresh = 0
        self.stamp = stamp

    def get(self, path):
        # http.client connects directly, does not follow redirects or use a proxy.
        self.http.request('GET',path,headers=self.headers)
        response = self.http.getresponse()
        if response.status != 200:
            raise ConnectionError('控制接口返回 HTTP '+str(response.status))
        return json.loads(response.read())

    def read(self):
        self.connect()
        if time.monotonic() >= self.refresh:
            self.types = {k:v.get('type','') for k,v in self.get('/proxies')['proxies'].items()}
            self.refresh = time.monotonic() + 60
        return self.get('/connections')


class History:
    """One aggregate per local day, route class, executable name and host."""
    def __init__(self, path):
        self.db = sqlite3.connect(path, timeout=1.5)
        self.db.execute("""CREATE TABLE IF NOT EXISTS usage (
            day TEXT, route TEXT, app TEXT, host TEXT, up INTEGER, down INTEGER,
            PRIMARY KEY(day,route,app,host)) WITHOUT ROWID""")

    def write(self, pending):
        with self.db:
            self.db.executemany("""INSERT INTO usage VALUES (?,?,?,?,?,?)
                ON CONFLICT(day,route,app,host) DO UPDATE SET
                up=up+excluded.up, down=down+excluded.down""",
                ((*k,*v) for k,v in pending.items()))

    def read(self, start='', end='9999-12-31'):
        data = {}
        for r,a,h,u,d in self.db.execute("""SELECT route,app,host,SUM(up),SUM(down)
                FROM usage WHERE day BETWEEN ? AND ? GROUP BY route,app,host""", (start,end)):
            data[(r,a,h)] = [u,d]
        return data

    def dates(self):
        return [row[0] for row in self.db.execute(
            'SELECT DISTINCT day FROM usage ORDER BY day DESC')]

    def close(self):
        self.db.close()


ALL_KEY = ('','','')
def with_gap(rows):
    out = {k:v for k,v in rows.items() if k!=ALL_KEY}
    if ALL_KEY in rows:
        diff = [max(0,x-y) for x,y in zip(rows[ALL_KEY],totals(out))]
        if any(diff):
            out[('未知','未分摊','短连接或断开前的流量等')] = diff
    return out


class Book:
    def __init__(self, history):
        self.history = history
        self.session, self.pending = {}, {}
        self.live = {}
        self.cache = None

    def accept(self, day, live, delta, change):
        self.live = live
        if not delta and not any(change):
            return
        for k,v in [*delta.items(),(ALL_KEY,change)]:
            add(self.session,k,*v)
            add(self.pending,(day,*k),*v)

    def flush(self):
        if self.pending:
            self.history.write(self.pending)
            self.pending.clear()
            self.cache = None

    def get(self, period):
        if period == '当前连接':
            return self.live
        if period == '本次统计':
            return with_gap(self.session)
        now = dt.date.today()
        day = now.isoformat()
        ranges = {
            '今天': (day,day),
            '近 7 天': ((now-dt.timedelta(days=6)).isoformat(),day),
            '近 30 天': ((now-dt.timedelta(days=29)).isoformat(),day),
            '本月': (day[:8]+'01',day),
            '全部记录': ('',day),
        }
        start,end = ranges.get(period,(period,period))
        if self.cache is None or self.cache[:2]!=(start,end):
            self.cache = (start,end,self.history.read(start,end))
        full = self.cache[2].copy()
        for (d,*key),v in self.pending.items():
            if start<=d<=end:
                k = tuple(key)
                a,b = full.get(k,(0,0))
                full[k] = [a+v[0],b+v[1]]
        return with_gap(full)


def grouped(data, split):
    """Rebuild the visible groups without changing saved aggregates."""
    if not split:
        result = {}
        for (route,app,host), pair in data.items():
            add(result,(route,browser_exe(app),host),*pair)
        return result
    names = {k[1] for k in data}
    counts = Counter(display_label(app) for app in names)
    result = {}
    for (route,app,host), pair in data.items():
        short = display_label(app)
        result[route,short if counts[short]==1 else app,host] = pair
    return result


def sample(queue,stop,split_event):
    api = LocalClash()
    engine = CounterEngine()
    resolver = WindowsOwners()
    before = 0
    while not stop.is_set():
        tick = time.monotonic()
        try:
            data = api.read()
            if tick-before>8:
                engine = CounterEngine()
            engine.split_mode(split_event.is_set())
            owners = resolver.lookup(engine.needed(data),engine.split)
            result = engine.step(data,api.types,owners)
            before = tick
            queue.put((dt.date.today().isoformat(),result,len(data.get('connections') or [])))
            delay = 0.5
        except Exception as exc:
            api.close()
            engine = CounterEngine()
            if isinstance(exc, FileNotFoundError):
                msg = '未找到 Clash Verge 配置'
            elif isinstance(exc,ConnectionError) and str(exc).startswith('控制接口返回 HTTP'):
                msg = str(exc)
            else:
                msg = '等待 Clash 内核连接'
            queue.put((None,msg,0))
            delay = 3
        stop.wait(max(0.05,delay-(time.monotonic()-tick)))
    api.close()


import queue as queues
import threading
import tkinter as tk
from tkinter import ttk, messagebox

BASE = '#f2f5f9'
TEXT = '#13283b'
MUTED = '#53697c'
TEAL = '#007665'
LINE = '#dce4eb'
PALE = '#e3f4f0'
SECTIONS = ('代理','直连','其他','全部')
PERIODS = ('本次统计','当前连接','今天','近 7 天','近 30 天','本月','全部记录')
GUIDE = """看哪个软件消耗套餐

选择「代理」查看经代理节点传输的估算值。左侧点软件名，右侧就会列出它访问的域名或 IP。点「全部软件」可按域名汇总。搜索框同时匹配软件和域名，顶部四项始终显示所选时段的总数。

「本次统计」从打开窗口时起累计新增字节。「当前连接」显示仍在连接中的累计量，含打开窗口前的部分，连接消失时会下降。其他时间范围只包含工具运行时记录的增量。默认点 × 会隐藏到托盘，右键托盘图标选择「退出」才停止。可在「设置」中修改。

开启「分开统计浏览器独立目录」后，使用独立用户数据目录的浏览器会分别记录，普通标签页和共享网络进程的配置无法拆分。关闭后会合并显示，新增记录只存浏览器名。重新开启不会拆分此前合并记录。

统计范围和误差

只读 Clash 的连接信息，不含绕过 Clash 的流量。以实际出口判断代理或直连。Windows 本地 TCP 端口用于补全软件名称，不能确定的显示为「未识别」。浏览器、node.exe 等可能承载多个服务，可以再按域名判断。这里只能看域名或 IP，不能定位到某一条对话、文件或网页内容。

每 0.5 秒采样。短连接和关闭前的部分流量可能无法分摊。它们与出口未知等流量一起放在「其他」，不自动算入代理。断线、休眠或内核重启后会重新计数，空档不回填。单位按 1 MB = 1,000,000 字节。节点倍率、协议开销及多设备用量会造成差异，账单以服务商为准。

本机数据

数据保存在 %LOCALAPPDATA%\\ClashMeter。traffic.sqlite3 保存每日软件名、域名或 IP、出站类别和字节数。独立目录只保存末级目录名或别名和路径短摘要。不会保存控制密钥、完整路径、命令行或请求内容。退出后移除数据库可清空历史。"""


def human(n):
    for unit,size in (('TB',10**12),('GB',10**9),('MB',10**6),('KB',1000)):
        if n>=size:
            value = n/size
            digits = 2 if value<10 else (1 if value<100 else 0)
            return f'{value:.{digits}f} {unit}'
    return f'{n:,} B'


def portion(x,y):
    if not y or not x:
        return '0%'
    if x/y<.001:
        return '<0.1%'
    return f'{100*x/y:.1f}%'


class Dashboard:
    def __init__(self,win,history,run=True,folder=None,tray=None,wake=None):
        self.folder = folder
        self.settings_path = folder/'settings.json' if folder else None
        self.prefs = read_settings(self.settings_path)
        self.flags = {k:tk.BooleanVar(win,value=v) for k,v in self.prefs.items()}
        self.split_event = threading.Event()
        if self.prefs['split_profiles']:
            self.split_event.set()
        self.tray = tray
        self.wake = wake
        self.closing = False
        self.hidden = False
        self._ui_timer = self._tick_timer = None
        if ICON.is_file():
            win.iconbitmap(default=str(ICON))
        self.win = win
        self.book = Book(history)
        self.q = queues.Queue()
        self.stop = threading.Event()
        self.begin = time.strftime('%H:%M:%S')
        self.last_save = time.monotonic()
        self.last_dates = 0
        self.last_day = dt.date.today()
        self.tab = '代理'
        self.selected = None
        self.sort = 'total'
        self.desc = True
        self.connected = False
        self.error = False
        win.title('ClashMeter  ·  流量统计')
        win.configure(bg=BASE)
        self.ratio = max(1, win.winfo_fpixels('1i')/96)
        s = self.s
        win.geometry(f'{min(s(1130),win.winfo_screenwidth()-s(30))}x{min(s(735),win.winfo_screenheight()-s(80))}')
        win.minsize(s(865),s(520))
        self.style = st = ttk.Style(win)
        st.theme_use('clam')
        st.configure('.',font=self.font(13))
        st.configure('TCombobox',fieldbackground='white',foreground=TEXT,arrowsize=s(16),
                     padding=s(7),bordercolor=LINE)
        # The clam theme otherwise uses white text on white after selecting a period.
        st.map('TCombobox',foreground=[('disabled',MUTED),('readonly',TEXT)],
               fieldbackground=[('readonly','white')],selectbackground=[('readonly','white')],
               selectforeground=[('readonly',TEXT)])
        st.configure('Treeview',rowheight=s(36),borderwidth=0,relief='flat',foreground=TEXT,
                     font=self.font(13),fieldbackground='white',background='white')
        st.map('Treeview',background=[('selected',PALE)],foreground=[('selected',TEAL)])
        st.configure('Treeview.Heading',font=self.font(12,True),padding=(s(4),s(8)),
                     foreground=MUTED,background='#f1f5f8',borderwidth=0,relief='flat')
        st.map('Treeview.Heading',background=[('active','#e8f0f5')])
        st.configure('Vertical.TScrollbar',arrowsize=s(11),background=LINE,troughcolor='#f7f9fa',
                     borderwidth=0,gripcount=0)
        win.option_add('*TCombobox*Listbox.font', self.font(14))
        self.frame = body = tk.Frame(win,bg=BASE)
        body.pack(fill='both',expand=True,padx=s(22),pady=s(15))
        top = tk.Frame(body,bg=BASE)
        top.pack(fill='x')
        self.label(top,'ClashMeter',24,TEXT,True).pack(side='left')
        self.state = self.label(top,'正在连接…',13,TEAL,True)
        self.state.pack(side='left',padx=s(20))
        self.settings_btn = self.button(top,'设置 ▾',self.settings_menu)
        self.settings_btn.pack(side='right')
        self.menu = tk.Menu(win,tearoff=False,font=self.font(14),bg='white',fg=TEXT,
                            activebackground=PALE,activeforeground=TEAL,relief='flat')
        for key, title in [('split_profiles','分开统计浏览器独立目录'),
                           ('close_to_tray','关闭窗口时最小化到托盘'),
                           ('start_hidden','启动时直接进入托盘')]:
            self.menu.add_checkbutton(label=title,variable=self.flags[key],
                command=lambda k=key:self.toggle(k),
                state='normal' if key=='split_profiles' or self.tray else 'disabled')
        self.menu.add_separator()
        if folder:
            self.menu.add_command(label='打开本地数据目录',command=lambda:os.startfile(folder))
        self.menu.add_command(label='使用说明',command=lambda:messagebox.showinfo('使用说明',GUIDE,parent=win))
        self.menu.add_separator()
        self.menu.add_command(label='退出并停止统计',command=self.close)
        if self.tray:
            self.button(top,'隐藏到托盘',self.hide).pack(side='right',padx=(0,s(8)))
        self.start_lbl = self.label(top,'本次开始  '+self.begin,12,MUTED)
        self.start_lbl.pack(side='right',padx=s(15))
        filters = tk.Frame(body,bg=BASE)
        filters.pack(fill='x',pady=(s(13),s(12)))
        self.period = tk.StringVar(value=PERIODS[0])
        self.combo = ttk.Combobox(filters,textvariable=self.period,values=PERIODS,state='readonly',
                                  width=13,font=self.font(14,True),height=15)
        self.combo.pack(side='left')
        self.combo.bind('<<ComboboxSelected>>',self.on_period)
        self.scope = self.label(filters,'',12,MUTED)
        self.scope.pack(side='left',padx=(s(12),0))
        self.query = tk.StringVar()
        self.button(filters,'清除',self.clear_search).pack(side='right',padx=(s(7),0))
        self.entry = tk.Entry(filters,textvariable=self.query,font=self.font(14),fg=TEXT,bg='white',
                              width=22,relief='flat',highlightcolor=TEAL,highlightthickness=1,
                              highlightbackground=LINE,insertbackground=TEAL)
        self.entry.pack(side='right',ipady=s(7))
        self.label(filters,'搜索软件或域名',12,MUTED).pack(side='right',padx=s(9))
        cards = tk.Frame(body,bg=BASE)
        cards.pack(fill='x')
        self.cards = {}
        labels = ('代理估算','直连','其他与未分摊','全部经过 Clash')
        for i,(tab,title) in enumerate(zip(SECTIONS,labels)):
            cards.columnconfigure(i,weight=1,uniform='a')
            box = tk.Frame(cards,padx=s(14),pady=s(10),cursor='hand2',highlightthickness=1,
                           highlightbackground=LINE)
            box.grid(row=0,column=i,sticky='nsew',padx=(s(10) if i else 0,0))
            title_lbl = self.label(box,title,13,MUTED,True)
            size_lbl = self.label(box,'0 B',24,TEXT,True)
            small = self.label(box,'',12,MUTED)
            title_lbl.pack(anchor='w')
            size_lbl.pack(anchor='w',pady=(s(2),s(1)))
            small.pack(anchor='w')
            self.cards[tab] = (box,title_lbl,size_lbl,small)
            for elem in self.cards[tab]:
                elem.bind('<Button-1>',lambda e,key=tab:self.change_tab(key))
        panels = tk.Frame(body,bg=BASE)
        panels.pack(fill='both',expand=True,pady=(s(14),s(9)))
        panels.columnconfigure(0,weight=35,uniform='b')
        panels.columnconfigure(1,weight=65,uniform='b')
        panels.rowconfigure(0,weight=1)
        left = tk.Frame(panels,bg='white',highlightbackground=LINE,highlightthickness=1)
        left.grid(row=0,column=0,sticky='nsew',padx=(0,s(10)))
        right = tk.Frame(panels,bg='white',highlightbackground=LINE,highlightthickness=1)
        right.grid(row=0,column=1,sticky='nsew')
        lt,rt = [tk.Frame(p,bg='white',height=s(49)) for p in (left,right)]
        for row in lt,rt:
            row.pack(fill='x',padx=s(12))
            row.pack_propagate(False)
        self.app_title = self.label(lt,'软件',16,TEXT,True)
        self.app_title.pack(side='left')
        self.button(lt,'全部软件',self.clear_app).pack(side='right')
        self.domain_title = self.label(rt,'目的地',16,TEXT,True)
        self.domain_title.pack(side='left')
        self.dom_sum = self.label(rt,'',12,TEAL,True)
        self.dom_sum.pack(side='right')
        self.apps = self.table(left,[('app','软件名称',155),('total','合计 ↓',88),('share','占比',65)])
        self.apps.bind('<<TreeviewSelect>>',self.on_app)
        self.domains = self.table(right,[('host','域名或 IP',255),('up','上传',92),
                                         ('down','下载',92),('total','合计',92),('share','占比',65)])
        for k in self.domains['columns']:
            self.domains.heading(k,command=lambda key=k:self.order(key))
        self.apps_map = {}
        self.domains_map = {}
        self.rendered = {}
        self.detail = self.label(body,'',12,TEXT)
        self.detail.pack(fill='x')
        self.foot = self.label(body,'',12,MUTED)
        self.foot.pack(fill='x',pady=(s(5),0))
        self.query.trace_add('write',lambda *_:self.on_search())
        self.win.bind('<Control-f>',lambda e:self.entry.focus_set())
        self.win.bind('<Escape>',lambda e:self.clear_search())
        self.domains.bind('<<TreeviewSelect>>',lambda e:self.show_details())
        self.win.protocol('WM_DELETE_WINDOW',self.on_window_close)
        self.change_tab('代理')
        if run:
            self.worker=threading.Thread(target=sample,args=(self.q,self.stop,self.split_event),daemon=True)
            self.worker.start()
            self._tick_timer=self.win.after(100,self.tick)
            self._ui_timer=self.win.after(150,self.pump)

    def settings_menu(self):
        anchor = self.settings_btn
        self.win.update_idletasks()
        x = max(0,anchor.winfo_rootx()+anchor.winfo_width()-self.menu.winfo_reqwidth())
        y = anchor.winfo_rooty()+anchor.winfo_height()+4
        try:
            self.menu.tk_popup(x,y)
        finally:
            self.menu.grab_release()

    def toggle(self,key):
        prefs = {k:v.get() for k,v in self.flags.items()}
        if self.settings_path:
            try:
                write_settings(self.settings_path,prefs)
            except OSError:
                self.flags[key].set(self.prefs[key])
                messagebox.showerror('设置未保存','请检查本地数据目录是否可写。',parent=self.win)
                return
        self.prefs = prefs
        if key=='split_profiles':
            if prefs[key]:
                self.split_event.set()
            else:
                self.split_event.clear()
            self.query.set('')
        self.clear_app()

    def hide(self):
        if self.tray and self.tray.active:
            self.hidden = True
            self.win.withdraw()
        else:
            self.win.iconify()

    def show(self):
        self.hidden = False
        self.win.deiconify()
        if self.win.state()=='iconic':
            self.win.state('normal')
        self.win.lift()
        self.win.focus_force()
        self.render()

    def on_window_close(self):
        if self.prefs['close_to_tray'] and self.tray and self.tray.active:
            self.hide()
        else:
            self.close()

    def pump(self):
        if self.closing:
            return
        try:
            if self.wake and self.wake.received():
                self.show()
            if self.tray:
                while not self.tray.events.empty():
                    cmd = self.tray.events.get_nowait()
                    if cmd=='quit':
                        self.close()
                        return
                    self.show()
                    if cmd=='settings':
                        self.settings_menu()
                if self.hidden and not self.tray.active:
                    self.show()
        finally:
            if not self.closing:
                self._ui_timer=self.win.after(150,self.pump)

    def s(self,n):
        return round(self.ratio*n)

    def font(self,n,bold=False):
        return ('Microsoft YaHei UI',-self.s(n),'bold' if bold else 'normal')

    def label(self,master,text,n,color=TEXT,bold=False):
        return tk.Label(master,text=text,fg=color,bg=master.cget('bg'),anchor='w',
                        font=self.font(n,bold),bd=0,padx=0,pady=0)

    def button(self,master,title,call):
        return tk.Button(master,text=title,command=call,bg='#e1eaf0',fg='#25465c',relief='flat',
                         activebackground=PALE,activeforeground=TEAL,bd=0,cursor='hand2',
                         font=self.font(12,True),padx=self.s(11),pady=self.s(6))

    def table(self,frame,cols):
        f = tk.Frame(frame,bg='white')
        f.pack(fill='both',expand=True)
        tv = ttk.Treeview(f,columns=[x[0] for x in cols],show='headings',selectmode='browse',height=4)
        for i,(key,title,width) in enumerate(cols):
            anchor = 'e' if i else 'w'
            tv.heading(key,text=title,anchor=anchor)
            tv.column(key,width=self.s(width),minwidth=self.s(60 if i==0 else width-8),stretch=(i==0),anchor=anchor)
        tv.tag_configure('shade',background='#f7f9fb')
        scroll = ttk.Scrollbar(f,orient='vertical',command=tv.yview)
        tv.configure(yscrollcommand=scroll.set)
        scroll.pack(side='right',fill='y')
        tv.pack(side='left',fill='both',expand=True)
        return tv


    def change_tab(self,key):
        self.tab = key
        for k,(box,title,value,small) in self.cards.items():
            sel = k==key
            bg = TEAL if sel else 'white'
            box.configure(bg=bg,highlightbackground=TEAL if sel else LINE)
            for t in title,small:
                t.configure(fg='#d7f5ec' if sel else MUTED,bg=bg)
            value.configure(fg='white' if sel else TEXT,bg=bg)
        self.clear_app()

    def on_period(self,event=None):
        self.combo.selection_clear()
        self.clear_app()

    def on_search(self):
        self.clear_app()

    def clear_search(self):
        self.query.set('')

    def clear_app(self):
        self.selected = None
        self.apps.selection_remove(*self.apps.selection())
        self.render()

    def on_app(self,event=None):
        ids = self.apps.selection()
        key = self.apps_map.get(ids[0]) if ids else None
        if key != self.selected:
            self.selected=key
            self.render()

    def order(self,key):
        self.desc = not self.desc if self.sort==key else key!='host'
        self.sort = key
        self.render()

    def populate(self,tree,mapping,data):
        last = self.rendered.get(tree, {})
        if last and list(last.items()) == data:
            return
        self.rendered[tree] = dict(data)
        keys = {k for k,_ in data}
        for item,k in list(mapping.items()):
            if k not in keys:
                tree.delete(item)
                del mapping[item]
        reverse = {v:k for k,v in mapping.items()}
        prior = {mapping[item]:i for i,item in enumerate(tree.get_children())}
        ids = []
        for i,(key,values) in enumerate(data):
            tags = ('shade',) if i%2 else ()
            item = reverse.get(key)
            if item is None:
                item = tree.insert('','end',values=values,tags=tags)
                mapping[item] = key
            elif prior.get(key)!=i or last.get(key)!=values:
                tree.item(item,values=values,tags=tags)
            ids.append(item)
        if tuple(ids)!=tree.get_children():
            tree.set_children('',*ids)

    def render(self):
        period = self.period.get()
        data = grouped(self.book.get(period),self.prefs['split_profiles'])
        live = period=='当前连接'
        self.scope.configure(text='活跃连接自建立起累计，断开后移除' if live else
                            ('仅累计本次打开后的新增流量' if period=='本次统计' else '仅含工具运行期间记录的流量'))
        parts = {k:[0,0] for k in SECTIONS}
        apps,domains = {},{}
        q = self.query.get().strip().casefold()
        details = []
        for (kind,app,host),(up,down) in data.items():
            cat = kind if kind in ('代理','直连') else '其他'
            add(parts,cat,up,down)
            add(parts,'全部',up,down)
            if self.tab not in ('全部',cat):
                continue
            if q and q not in app.casefold() and q not in host.casefold():
                continue
            add(apps,app,up,down)
            details.append((app,host,up,down))
        for t,(u,d) in parts.items():
            _,_,val,small = self.cards[t]
            val.configure(text=human(u+d))
            small.configure(text=f'↑ {human(u)}    ↓ {human(d)}')
        if self.selected not in apps:
            self.selected = None
        for app,host,up,down in details:
            if not self.selected or self.selected == app:
                add(domains,host,up,down)
        a_total = sum(totals(apps))
        self.app_title.configure(text=f'软件  {len(apps)}')
        rows = sorted(apps.items(),key=lambda p:(-sum(p[1]),p[0].casefold()))
        self.populate(self.apps,self.apps_map,[(a,(a,human(sum(v)),portion(sum(v),a_total))) for a,v in rows])
        prefix = self.selected or '全部软件'
        if len(prefix)>21:
            prefix=prefix[:20]+'…'
        self.domain_title.configure(text=f'{prefix}  ·  {len(domains)} 个目的地')
        up,down = totals(domains)
        total = up+down
        self.dom_sum.configure(text=f'↑ {human(up)}    ↓ {human(down)}    合计 {human(total)}')
        heads = {'host':'域名或 IP','up':'上传','down':'下载','total':'合计','share':'占比'}
        for k,label in heads.items():
            self.domains.heading(k,text=label+((' ↓' if self.desc else ' ↑') if k==self.sort else ''))
        def order(pair):
            h,(u,d) = pair
            return {'host':h,'up':u,'down':d,'total':u+d,'share':u+d}[self.sort]
        rows = sorted(domains.items(),key=order,reverse=self.desc)
        self.populate(self.domains,self.domains_map,
                      [(h,(h,human(u),human(d),human(u+d),portion(u+d,total))) for h,(u,d) in rows])
        self.current = domains
        self.show_details()
        if not self.error:
            mode = '独立目录分开统计' if self.prefs['split_profiles'] else '独立目录合并统计'
            close = ('关闭窗口后继续在托盘统计' if self.prefs['close_to_tray'] and
                     self.tray and self.tray.active else '关闭窗口后停止统计')
            self.foot.configure(text=f'{mode}    ·    {close}    ·    仅含经过 Clash 的流量，短连接可能漏计。',fg=MUTED)

    def show_details(self):
        selection = self.domains.selection()
        h = self.domains_map.get(selection[0]) if selection else ''
        if h and h in self.current:
            u,d = self.current[h]
            msg = f'{h}    上传 {u:,} B    下载 {d:,} B'
        elif not self.current:
            if self.query.get().strip():
                msg = '没有匹配结果。可以清除搜索，或切换上方的流量类别。'
            elif self.period.get()=='本次统计':
                msg = '正在等待新增流量。切换到「当前连接」可立即查看仍在活动的连接。'
            else:
                msg = '此范围暂无记录。可以切换时段或流量类别。'
        else:
            msg = '点左侧软件查看它的目的地，点击右侧表头排序。' if self.tab!='其他' else '其他包含未知出口及未分摊的差额，未计入代理估算。'
        self.detail.configure(text=msg)

    def receive(self):
        changed = False
        while not self.q.empty():
            day,value,count = self.q.get_nowait()
            if day is None:
                self.book.live = {}
                self.state.configure(text=value+'，正在重试',fg='#9a5510')
                self.connected = False
            else:
                self.book.accept(day,*value)
                self.state.configure(text=f'●  正在统计   ·   {count} 条活动连接',fg=TEAL)
                self.connected = True
            changed = True
        return changed

    def save(self):
        try:
            self.book.flush()
            self.error = False
            return True
        except sqlite3.Error:
            self.error = True
            self.foot.configure(text='未能写入历史文件。当前数据仍在内存中，请检查文件夹写入权限或磁盘空间。',fg='#ae4324')
            return False

    def tick(self):
        try:
            changed = self.receive()
            tick = time.monotonic()
            if tick-self.last_save>=10:
                self.save()
                self.last_save = tick
            if tick-self.last_dates>30 or dt.date.today()!=self.last_day:
                self.last_day = dt.date.today()
                dates = set(self.book.history.dates()) | {k[0] for k in self.book.pending}
                self.combo.configure(values=(*PERIODS,*sorted(dates,reverse=True)))
                self.last_dates = tick
            if changed and not self.hidden:
                self.render()
        finally:
            if not self.closing:
                self._tick_timer=self.win.after(900,self.tick)

    def close(self):
        self.receive()
        if not self.save() and not messagebox.askyesno('无法保存','还有流量未写入文件。仍要退出吗？',parent=self.win):
            return
        self.closing = True
        for token in (self._ui_timer,self._tick_timer):
            if token:
                self.win.after_cancel(token)
        self.stop.set()
        if self.tray:
            self.tray.stop()
        self.book.history.close()
        self.win.destroy()


def main():
    import msvcrt
    try:
        C.windll.shcore.SetProcessDpiAwareness(1)
    except Exception:
        pass
    win=tk.Tk()
    win.withdraw()
    folder = Path(os.environ['LOCALAPPDATA'])/'ClashMeter'
    try:
        folder.mkdir(parents=True, exist_ok=True)
        lock=(folder/'traffic.lock').open('a+b')
        wake=WakeEvent(folder)
    except OSError:
        messagebox.showerror('无法启动','无法访问本地数据目录。请检查文件夹权限。',parent=win)
        win.destroy()
        return
    with lock:
        try:
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
        except OSError:
            wake.signal()
            wake.close()
            win.destroy()
            return
        try:
            db = History(folder/'traffic.sqlite3')
            db.dates()
        except sqlite3.Error:
            messagebox.showerror('无法启动','无法访问 traffic.sqlite3。请检查文件夹权限或文件状态。',parent=win)
            wake.close()
            win.destroy()
            return
        tray = Tray(ICON, 'ClashMeter · 双击显示，右键设置或退出')
        try:
            ready = tray.start()
            app = Dashboard(win,db,folder=folder,tray=tray if ready else None,wake=wake)
            if ready and ('--background' in sys.argv or app.prefs['start_hidden']):
                app.hide()
            else:
                win.deiconify()
            win.mainloop()
        finally:
            tray.stop()
            wake.close()


if __name__=='__main__':
    main()
