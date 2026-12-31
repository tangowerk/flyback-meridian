/* A small curses, see curses.h.

   SPDX-License-Identifier: MIT-0
   Copyright 2026 tangowerk. Do with it whatever you like. */
#include "curses.h"

#include <errno.h>
#include <poll.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#define PAIRS 64
#define NOTHING 0u /* On the terminal is something, but nobody knows what. */

WINDOW *stdscr, *curscr, *newscr;
int LINES, COLS, COLORS = 8, COLOR_PAIRS = PAIRS, TABSIZE = 8, ESCDELAY = 30;
char ttytype[] = "xterm-256color";

static struct { short ink, paper; } pairs[PAIRS];
static struct termios before, now, shell_mode, prog_mode;
static bool is_on, is_echo = true, has_before, returns = true;
static int half_delay, visible = 1, shown = 1;
static int back[16], backs;

/* What goes to the terminal, all of a picture at once. */
static char out[8192];
static size_t outs;

static void flush(void) {
    size_t at = 0;
    while (at < outs) {
        ssize_t n = write(STDOUT_FILENO, out + at, outs - at);
        if (n < 0 && errno != EINTR && errno != EAGAIN) break;
        if (n > 0) at += (size_t)n;
    }
    outs = 0;
}

static void put(const char *text, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (outs == sizeof out) flush();
        out[outs++] = text[i];
    }
}

static void puts_(const char *text) { put(text, strlen(text)); }

static void go(int y, int x) {
    char code[40];
    put(code, (size_t)snprintf(code, sizeof code, "\x1b[%d;%dH", y + 1, x + 1));
}

static void put_letter(unsigned c) {
    char b[4];
    if (c < 0x80) {
        b[0] = (char)c;
        put(b, 1);
    } else if (c < 0x800) {
        b[0] = (char)(0xC0 | c >> 6), b[1] = (char)(0x80 | (c & 63));
        put(b, 2);
    } else if (c < 0x10000) {
        b[0] = (char)(0xE0 | c >> 12), b[1] = (char)(0x80 | (c >> 6 & 63)), b[2] = (char)(0x80 | (c & 63));
        put(b, 3);
    } else {
        b[0] = (char)(0xF0 | c >> 18), b[1] = (char)(0x80 | (c >> 12 & 63)), b[2] = (char)(0x80 | (c >> 6 & 63)), b[3] = (char)(0x80 | (c & 63));
        put(b, 4);
    }
}

static void look(attr_t a) {
    char code[64];
    int n = snprintf(code, sizeof code, "\x1b[0%s%s%s%s%s", a & A_BOLD ? ";1" : "", a & A_DIM ? ";2" : "", a & A_UNDERLINE ? ";4" : "", a & A_BLINK ? ";5" : "", a & A_REVERSE ? ";7" : "");
    int pair = PAIR_NUMBER(a);
    if (pair) {
        short ink = pairs[pair].ink, paper = pairs[pair].paper;
        if (ink >= 0) n += snprintf(code + n, sizeof code - (size_t)n, ink < 8 ? ";%d" : ";38;5;%d", ink < 8 ? 30 + ink : ink);
        if (paper >= 0) n += snprintf(code + n, sizeof code - (size_t)n, paper < 8 ? ";%d" : ";48;5;%d", paper < 8 ? 40 + paper : paper);
    }
    puts_(code);
    puts_("m");
}

/* Windows */

static chtype *cell(const WINDOW *w, int y, int x) { return w->_cells + (size_t)y * (size_t)w->_stride + x; }

/* A row is to be shown, also by the windows that this one is a part of. */
static void touch(WINDOW *w, int y) {
    for (; w; y += w->_begy, w = w->_parent, y -= w ? w->_begy : 0) w->_changed[y] = 1;
}

/* A letter that is there already changes nothing: then a window that lies over this one stays. */
static void set(WINDOW *w, int y, int x, chtype c) {
    chtype *at = cell(w, y, x);
    if (*at == c) return;
    *at = c;
    touch(w, y);
}

static WINDOW *window(int rows, int columns, int y, int x, WINDOW *parent) {
    if (rows <= 0) rows = LINES - y;
    if (columns <= 0) columns = COLS - x;
    if (rows <= 0 || columns <= 0 || rows > 4096 || columns > 4096 || y < 0 || x < 0) return NULL;
    if (parent && (y < parent->_begy || x < parent->_begx || y + rows > parent->_begy + parent->_maxy || x + columns > parent->_begx + parent->_maxx)) return NULL;
    WINDOW *w = calloc(1, sizeof *w);
    if (!w) return NULL;
    w->_maxy = rows, w->_maxx = columns, w->_begy = y, w->_begx = x, w->_delay = -1, w->_bottom = rows - 1, w->_bkgd = ' ', w->_parent = parent;
    w->_changed = malloc((size_t)rows);
    if (!w->_changed) return free(w), NULL;
    memset(w->_changed, 1, (size_t)rows);
    if (parent) {
        w->_stride = parent->_stride, w->_cells = cell(parent, y - parent->_begy, x - parent->_begx), w->_bkgd = parent->_bkgd, w->_attrs = parent->_attrs;
        return w;
    }
    w->_stride = columns;
    w->_cells = malloc((size_t)rows * (size_t)columns * sizeof *w->_cells);
    if (!w->_cells) {
        free(w->_changed);
        free(w);
        return NULL;
    }
    for (int i = 0; i < rows * columns; i++) w->_cells[i] = ' ';
    return w;
}

WINDOW *newwin(int rows, int columns, int y, int x) { return window(rows, columns, y, x, NULL); }
WINDOW *subwin(WINDOW *w, int rows, int columns, int y, int x) {
    if (!w) return NULL;
    return window(rows > 0 ? rows : w->_begy + w->_maxy - y, columns > 0 ? columns : w->_begx + w->_maxx - x, y, x, w);
}
WINDOW *derwin(WINDOW *w, int rows, int columns, int y, int x) { return w ? subwin(w, rows, columns, y + w->_begy, x + w->_begx) : NULL; }

WINDOW *dupwin(WINDOW *w) {
    WINDOW *n = w ? newwin(w->_maxy, w->_maxx, w->_begy, w->_begx) : NULL;
    if (!n) return NULL;
    for (int y = 0; y < w->_maxy; y++) memcpy(cell(n, y, 0), cell(w, y, 0), (size_t)w->_maxx * sizeof(chtype));
    n->_attrs = w->_attrs, n->_bkgd = w->_bkgd, n->_cury = w->_cury, n->_curx = w->_curx, n->_keypad = w->_keypad, n->_scroll = w->_scroll, n->_leave = w->_leave, n->_delay = w->_delay;
    return n;
}

int delwin(WINDOW *w) {
    if (!w) return ERR;
    if (!w->_parent) free(w->_cells);
    free(w->_changed);
    free(w);
    return OK;
}

int mvwin(WINDOW *w, int y, int x) {
    if (!w || w->_parent || y < 0 || x < 0 || y + w->_maxy > LINES || x + w->_maxx > COLS) return ERR;
    w->_begy = y, w->_begx = x;
    return touchwin(w);
}

/* The terminal */

static void size(void) {
    struct winsize s;
    const char *rows = getenv("LINES"), *columns = getenv("COLUMNS");
    if (ioctl(STDOUT_FILENO, TIOCGWINSZ, &s) || !s.ws_row || !s.ws_col) s.ws_row = 24, s.ws_col = 80;
    LINES = rows && atoi(rows) > 0 ? atoi(rows) : s.ws_row, COLS = columns && atoi(columns) > 0 ? atoi(columns) : s.ws_col;
}

static int set_mode(void) { return tcsetattr(STDIN_FILENO, TCSADRAIN, &now) ? ERR : OK; }

static void enter(void) {
    puts_("\x1b[?1049h\x1b[0m\x1b[2J\x1b[H\x1b[?1h");
    shown = 1;
    for (int i = 0; i < LINES * COLS; i++) curscr->_cells[i] = NOTHING;
    is_on = true;
}

static void at_exit(void) {
    if (is_on) endwin();
}

WINDOW *initscr(void) {
    if (stdscr) return stdscr;
    size();
    has_before = !tcgetattr(STDIN_FILENO, &before);
    now = shell_mode = prog_mode = before;
    /* Letters come at once with raw() or cbreak() only, but nobody sees them twice. */
    now.c_lflag &= ~(tcflag_t)ECHO;
    now.c_iflag &= ~(tcflag_t)ICRNL;
    if (has_before) set_mode();
    curscr = newwin(LINES, COLS, 0, 0), newscr = newwin(LINES, COLS, 0, 0), stdscr = newwin(LINES, COLS, 0, 0);
    if (!curscr || !newscr || !stdscr) {
        fputs("curses: no memory\n", stderr);
        exit(1);
    }
    fflush(stdout);
    enter();
    atexit(at_exit);
    return stdscr;
}

SCREEN *newterm(const char *type, FILE *to, FILE *from) {
    (void)type, (void)to, (void)from;
    return (SCREEN *)initscr();
}

int endwin(void) {
    if (!is_on) return ERR;
    is_on = false;
    puts_("\x1b[0m\x1b[?1l\x1b[?25h\x1b[?1049l");
    flush();
    if (has_before) tcsetattr(STDIN_FILENO, TCSADRAIN, &before);
    return OK;
}

bool isendwin(void) { return stdscr && !is_on; }

static int local(tcflag_t off, tcflag_t on) {
    now.c_lflag = (now.c_lflag & ~off) | on;
    now.c_cc[VMIN] = 1, now.c_cc[VTIME] = 0;
    half_delay = 0;
    return set_mode();
}

int cbreak(void) { return local(ICANON, ISIG); }
int nocbreak(void) { return local(0, ICANON); }
int raw(void) { return local(ICANON | ISIG | IEXTEN, 0); }
int noraw(void) { return local(0, ICANON | ISIG | IEXTEN); }
int echo(void) { return is_echo = true, OK; }
int noecho(void) { return is_echo = false, OK; }
int nl(void) { return returns = true, OK; }
int nonl(void) { return returns = false, OK; }
int halfdelay(int tenths) { return cbreak(), half_delay = tenths, OK; }
int def_prog_mode(void) { return prog_mode = now, OK; }
int reset_prog_mode(void) { return now = prog_mode, set_mode(); }
int def_shell_mode(void) { return tcgetattr(STDIN_FILENO, &shell_mode) ? ERR : OK; }
int reset_shell_mode(void) { return tcsetattr(STDIN_FILENO, TCSADRAIN, &shell_mode) ? ERR : OK; }
int typeahead(int fd) { return (void)fd, OK; }
int baudrate(void) { return 38400; }
char erasechar(void) { return has_before ? (char)before.c_cc[VERASE] : 127; }
char killchar(void) { return has_before ? (char)before.c_cc[VKILL] : 21; }
char *longname(void) { return ttytype; }
char *termname(void) { return ttytype; }

int curs_set(int how) {
    int old = visible;
    visible = how;
    return old;
}

int beep(void) { return puts_("\a"), flush(), OK; }
int flash(void) { return beep(); }

int napms(int ms) {
    struct timespec t = {ms / 1000, ms % 1000 * 1000000L};
    return nanosleep(&t, NULL) ? ERR : OK;
}

int mvcur(int oldy, int oldx, int y, int x) {
    (void)oldy, (void)oldx;
    if (y < 0 || x < 0 || y >= LINES || x >= COLS) return ERR;
    go(y, x);
    flush();
    return OK;
}

/* Colours */

bool has_colors(void) { return true; }
bool can_change_color(void) { return false; }
int use_default_colors(void) { return OK; }

int start_color(void) {
    COLORS = 256;
    return OK;
}

int init_pair(short pair, short ink, short paper) {
    if (pair < 1 || pair >= PAIRS || ink > 255 || paper > 255) return ERR;
    if (pairs[pair].ink == ink && pairs[pair].paper == paper) return OK;
    pairs[pair].ink = ink, pairs[pair].paper = paper;
    /* What has it already is drawn once more. */
    if (curscr)
        for (int i = 0; i < LINES * COLS; i++)
            if (PAIR_NUMBER(curscr->_cells[i]) == pair) curscr->_cells[i] = NOTHING;
    return OK;
}

int pair_content(short pair, short *ink, short *paper) {
    if (pair < 0 || pair >= PAIRS) return ERR;
    *ink = pair ? pairs[pair].ink : COLOR_WHITE, *paper = pair ? pairs[pair].paper : COLOR_BLACK;
    return OK;
}

/* From windows to the terminal */

int wnoutrefresh(WINDOW *w) {
    if (!w) return ERR;
    if (w == curscr) {
        curscr->_clear = true;
        return OK;
    }
    for (int y = 0; y < w->_maxy && y + w->_begy < LINES; y++) {
        int n = w->_maxx < COLS - w->_begx ? w->_maxx : COLS - w->_begx;
        if (n > 0 && (w->_changed[y] || w->_clear)) memcpy(cell(newscr, y + w->_begy, w->_begx), cell(w, y, 0), (size_t)n * sizeof(chtype));
    }
    if (w->_clear) newscr->_clear = true;
    w->_clear = false;
    memset(w->_changed, 0, (size_t)w->_maxy);
    if (!w->_leave) newscr->_cury = w->_begy + w->_cury, newscr->_curx = w->_begx + (w->_curx < w->_maxx ? w->_curx : w->_maxx - 1);
    return OK;
}

int doupdate(void) {
    if (!stdscr) return ERR;
    if (!is_on) {
        if (has_before) set_mode();
        enter();
    }
    if (newscr->_clear || curscr->_clear) {
        puts_("\x1b[0m\x1b[2J");
        for (int i = 0; i < LINES * COLS; i++) curscr->_cells[i] = ' ';
        newscr->_clear = curscr->_clear = false;
    }
    attr_t is = ~0u;
    if (shown && memcmp(curscr->_cells, newscr->_cells, (size_t)LINES * (size_t)COLS * sizeof(chtype))) puts_("\x1b[?25l"), shown = 0;
    for (int y = 0; y < LINES; y++) {
        int at = -1;
        for (int x = 0; x < COLS; x++) {
            chtype c = *cell(newscr, y, x), *old = cell(curscr, y, x);
            if (c == *old) continue;
            /* A few letters are as quick as the way over them. */
            if (at < 0 || x - at > 6) go(y, x);
            else
                for (; at < x; at++) {
                    chtype between = *cell(newscr, y, at);
                    if ((between & A_ATTRIBUTES) != is) look(is = between & A_ATTRIBUTES);
                    put_letter(between & A_CHARTEXT);
                }
            if ((c & A_ATTRIBUTES) != is) look(is = c & A_ATTRIBUTES);
            unsigned letter = c & A_CHARTEXT;
            /* The last place of all would move everything up. */
            if (y == LINES - 1 && x == COLS - 1) puts_("\x1b[?7l"), put_letter(letter), puts_("\x1b[?7h");
            else put_letter(letter);
            *old = c, at = x + 1;
        }
    }
    if (is != ~0u && is) puts_("\x1b[0m");
    go(curscr->_cury = newscr->_cury, curscr->_curx = newscr->_curx);
    if (visible && !shown) puts_("\x1b[?25h"), shown = 1;
    if (!visible && shown) puts_("\x1b[?25l"), shown = 0;
    flush();
    return OK;
}

int wrefresh(WINDOW *w) { return wnoutrefresh(w) == ERR ? ERR : doupdate(); }
int redrawwin(WINDOW *w) { return w ? (w->_clear = true, OK) : ERR; }
int touchwin(WINDOW *w) { return w ? touchline(w, 0, w->_maxy) : ERR; }
int untouchwin(WINDOW *w) { return w ? (memset(w->_changed, 0, (size_t)w->_maxy), OK) : ERR; }

int touchline(WINDOW *w, int from, int n) {
    if (!w || from < 0) return ERR;
    for (int y = from; y < w->_maxy && y - from < n; y++) touch(w, y);
    return OK;
}

int clearok(WINDOW *w, bool on) { return w ? (w->_clear = on, OK) : ERR; }
int leaveok(WINDOW *w, bool on) { return w ? (w->_leave = on, OK) : ERR; }
int scrollok(WINDOW *w, bool on) { return w ? (w->_scroll = on, OK) : ERR; }
int idlok(WINDOW *w, bool on) { return (void)on, w ? OK : ERR; }
int keypad(WINDOW *w, bool on) { return w ? (w->_keypad = on, OK) : ERR; }
int nodelay(WINDOW *w, bool on) { return w ? (w->_delay = on ? 0 : -1, OK) : ERR; }
int notimeout(WINDOW *w, bool on) { return (void)on, w ? OK : ERR; }
int meta(WINDOW *w, bool on) { return (void)w, (void)on, OK; }
int intrflush(WINDOW *w, bool on) { return (void)w, (void)on, OK; }
void wtimeout(WINDOW *w, int ms) {
    if (w) w->_delay = ms;
}

static int copy(const WINDOW *from, WINDOW *to, bool all) {
    if (!from || !to) return ERR;
    for (int y = 0; y < from->_maxy; y++)
        for (int x = 0; x < from->_maxx; x++) {
            int ty = y + from->_begy - to->_begy, tx = x + from->_begx - to->_begx;
            chtype c = *cell(from, y, x);
            if (ty >= 0 && tx >= 0 && ty < to->_maxy && tx < to->_maxx && (all || (c & A_CHARTEXT) != ' ')) set(to, ty, tx, c);
        }
    return OK;
}

int overlay(const WINDOW *from, WINDOW *to) { return copy(from, to, false); }
int overwrite(const WINDOW *from, WINDOW *to) { return copy(from, to, true); }

/* Letters */

static chtype blank(const WINDOW *w) { return w->_bkgd; }

/* With what the window has for all: its background and its attributes. */
static chtype dressed(const WINDOW *w, chtype c) {
    chtype a = (c & A_ATTRIBUTES) | w->_attrs;
    if (c & A_COLOR) a = (a & ~A_COLOR) | (c & A_COLOR);
    if (!(a & A_COLOR)) a |= w->_bkgd & A_COLOR;
    a |= w->_bkgd & A_ATTRIBUTES & ~A_COLOR;
    c &= A_CHARTEXT;
    return a | (c == ' ' ? w->_bkgd & A_CHARTEXT : c);
}

static void erase_(WINDOW *w, int y, int from, int to) {
    for (int x = from; x < to; x++) set(w, y, x, blank(w));
}

int wmove(WINDOW *w, int y, int x) {
    if (!w || y < 0 || x < 0 || y >= w->_maxy || x >= w->_maxx) return ERR;
    w->_cury = y, w->_curx = x;
    return OK;
}

/* The rows from `top` to `bottom` go up by n, or down. */
static void shift(WINDOW *w, int top, int bottom, int n) {
    int rows = bottom - top + 1, by = n < 0 ? -n : n;
    if (by > rows) by = rows;
    for (int i = 0; i < rows; i++) {
        int y = n > 0 ? top + i : bottom - i, from = n > 0 ? y + by : y - by;
        if (from >= top && from <= bottom) memmove(cell(w, y, 0), cell(w, from, 0), (size_t)w->_maxx * sizeof(chtype)), touch(w, y);
        else erase_(w, y, 0, w->_maxx);
    }
}

int wscrl(WINDOW *w, int n) {
    if (!w || !w->_scroll) return ERR;
    shift(w, w->_top, w->_bottom, n);
    return OK;
}

int wsetscrreg(WINDOW *w, int top, int bottom) {
    if (!w || top < 0 || bottom < top || bottom >= w->_maxy) return ERR;
    w->_top = top, w->_bottom = bottom;
    return OK;
}

static int down(WINDOW *w) {
    if (w->_cury == w->_bottom) {
        if (!w->_scroll) return ERR;
        shift(w, w->_top, w->_bottom, 1);
    } else if (w->_cury < w->_maxy - 1) w->_cury++;
    return OK;
}

int waddch(WINDOW *w, chtype c) {
    if (!w) return ERR;
    chtype letter = c & A_CHARTEXT;
    if (letter == '\n') {
        erase_(w, w->_cury, w->_curx, w->_maxx);
        w->_curx = 0;
        return down(w);
    }
    if (letter == '\r') return w->_curx = 0, OK;
    if (letter == '\b') return w->_curx -= w->_curx > 0, OK;
    if (letter == '\t') {
        do {
            if (waddch(w, (c & A_ATTRIBUTES) | ' ') == ERR) return ERR;
        } while (w->_curx % TABSIZE);
        return OK;
    }
    if (letter < 32 || letter == 127) {
        waddch(w, (c & A_ATTRIBUTES) | '^');
        return waddch(w, (c & A_ATTRIBUTES) | (letter ^ 64));
    }
    if (w->_curx >= w->_maxx) return ERR;
    set(w, w->_cury, w->_curx, dressed(w, c));
    if (++w->_curx < w->_maxx) return OK;
    if (w->_cury == w->_maxy - 1 && !w->_scroll) return w->_curx = w->_maxx - 1, ERR;
    w->_curx = 0;
    return down(w);
}

/* The next letter of UTF-8; what isn't any stands for itself, as Latin-1. */
static unsigned letter(const unsigned char **text, const unsigned char *end) {
    const unsigned char *t = *text;
    unsigned c = *t, more = c >= 0xF0 && c < 0xF5 ? 3 : c >= 0xE0 && c < 0xF0 ? 2 : c >= 0xC2 && c < 0xE0 ? 1 : 0;
    unsigned all = c & (0x3Fu >> more);
    *text = t + 1;
    if (!more) return c;
    for (unsigned i = 1; i <= more; i++) {
        if ((end && t + i >= end) || (t[i] & 0xC0) != 0x80) return c;
        all = all << 6 | (t[i] & 0x3Fu);
    }
    *text = t + 1 + more;
    return all;
}

int waddnstr(WINDOW *w, const char *text, int n) {
    if (!w || !text) return ERR;
    const unsigned char *t = (const unsigned char *)text, *end = n < 0 ? NULL : t + n;
    while ((!end || t < end) && *t)
        if (waddch(w, letter(&t, end)) == ERR) return ERR;
    return OK;
}

int winsch(WINDOW *w, chtype c) {
    if (!w) return ERR;
    chtype *at = cell(w, w->_cury, w->_curx);
    memmove(at + 1, at, (size_t)(w->_maxx - w->_curx - 1) * sizeof *at);
    *at = dressed(w, c);
    touch(w, w->_cury);
    return OK;
}

int wdelch(WINDOW *w) {
    if (!w) return ERR;
    chtype *at = cell(w, w->_cury, w->_curx);
    memmove(at, at + 1, (size_t)(w->_maxx - w->_curx - 1) * sizeof *at);
    *cell(w, w->_cury, w->_maxx - 1) = blank(w);
    touch(w, w->_cury);
    return OK;
}

int winsdelln(WINDOW *w, int n) {
    if (!w) return ERR;
    shift(w, w->_cury, w->_maxy - 1, -n);
    return OK;
}

int werase(WINDOW *w) {
    if (!w) return ERR;
    for (int y = 0; y < w->_maxy; y++) erase_(w, y, 0, w->_maxx);
    w->_cury = w->_curx = 0;
    return OK;
}

int wclear(WINDOW *w) { return werase(w) == ERR ? ERR : clearok(w, true); }

int wclrtoeol(WINDOW *w) {
    if (!w) return ERR;
    erase_(w, w->_cury, w->_curx, w->_maxx);
    return OK;
}

int wclrtobot(WINDOW *w) {
    if (wclrtoeol(w) == ERR) return ERR;
    for (int y = w->_cury + 1; y < w->_maxy; y++) erase_(w, y, 0, w->_maxx);
    return OK;
}

int whline(WINDOW *w, chtype c, int n) {
    if (!w) return ERR;
    for (int x = w->_curx; x < w->_maxx && x - w->_curx < n; x++) set(w, w->_cury, x, dressed(w, c & A_CHARTEXT ? c : c | ACS_HLINE));
    return OK;
}

int wvline(WINDOW *w, chtype c, int n) {
    if (!w) return ERR;
    for (int y = w->_cury; y < w->_maxy && y - w->_cury < n; y++) set(w, y, w->_curx, dressed(w, c & A_CHARTEXT ? c : c | ACS_VLINE));
    return OK;
}

int wborder(WINDOW *w, chtype l, chtype r, chtype t, chtype b, chtype tl, chtype tr, chtype bl, chtype br) {
    if (!w) return ERR;
    int y = w->_cury, x = w->_curx, right = w->_maxx - 1, bottom = w->_maxy - 1;
#define EDGE(at_y, at_x, c, other) set(w, at_y, at_x, dressed(w, (c) & A_CHARTEXT ? (c) : (c) | (other)))
    for (int i = 0; i <= right; i++) EDGE(0, i, t, ACS_HLINE), EDGE(bottom, i, b, ACS_HLINE);
    for (int i = 0; i <= bottom; i++) EDGE(i, 0, l, ACS_VLINE), EDGE(i, right, r, ACS_VLINE);
    EDGE(0, 0, tl, ACS_ULCORNER), EDGE(0, right, tr, ACS_URCORNER), EDGE(bottom, 0, bl, ACS_LLCORNER), EDGE(bottom, right, br, ACS_LRCORNER);
    w->_cury = y, w->_curx = x;
    return OK;
}

static attr_t with(attr_t old, attr_t a) { return (a & A_COLOR ? old & ~A_COLOR : old) | a; }

int wattron(WINDOW *w, attr_t a) { return w ? (w->_attrs = with(w->_attrs, a & A_ATTRIBUTES), OK) : ERR; }
int wattroff(WINDOW *w, attr_t a) { return w ? (w->_attrs &= ~(a & A_COLOR ? a | A_COLOR : a), OK) : ERR; }
int wattrset(WINDOW *w, attr_t a) { return w ? (w->_attrs = a & A_ATTRIBUTES, OK) : ERR; }

int wchgat(WINDOW *w, int n, attr_t a, short pair, const void *none) {
    (void)none;
    if (!w) return ERR;
    for (int x = w->_curx; x < w->_maxx && (n < 0 || x - w->_curx < n); x++) {
        set(w, w->_cury, x, (*cell(w, w->_cury, x) & A_CHARTEXT) | (a & A_ATTRIBUTES & ~A_COLOR) | COLOR_PAIR(pair));
    }
    return OK;
}

void wbkgdset(WINDOW *w, chtype c) {
    if (w) w->_bkgd = c & A_CHARTEXT ? c : c | ' ';
}

int wbkgd(WINDOW *w, chtype c) {
    if (!w) return ERR;
    chtype old = w->_bkgd;
    wbkgdset(w, c);
    for (int y = 0; y < w->_maxy; y++)
        for (int x = 0; x < w->_maxx; x++) {
            chtype is = *cell(w, y, x), a = is & A_ATTRIBUTES;
            if ((a & A_COLOR) == (old & A_COLOR)) a = (a & ~A_COLOR) | (w->_bkgd & A_COLOR);
            a = (a & ~(old & A_ATTRIBUTES & ~A_COLOR)) | (w->_bkgd & A_ATTRIBUTES & ~A_COLOR);
            set(w, y, x, (is & A_CHARTEXT) == (old & A_CHARTEXT) ? a | (w->_bkgd & A_CHARTEXT) : a | (is & A_CHARTEXT));
        }
    return OK;
}

chtype winch(WINDOW *w) { return w ? *cell(w, w->_cury, w->_curx < w->_maxx ? w->_curx : w->_maxx - 1) : (chtype)ERR; }

int winnstr(WINDOW *w, char *text, int n) {
    if (!w || !text) return ERR;
    int i = 0;
    /* One byte for each: what has none is a question mark. */
    for (int x = w->_curx; x < w->_maxx && (n < 0 || i < n); x++) {
        chtype c = *cell(w, w->_cury, x) & A_CHARTEXT;
        text[i++] = c < 128 ? (char)c : '?';
    }
    text[i] = 0;
    return i;
}

int vw_printw(WINDOW *w, const char *form, va_list args) {
    char some[512], *text = some;
    va_list again;
    va_copy(again, args);
    int n = vsnprintf(some, sizeof some, form, args);
    if (n >= (int)sizeof some && (text = malloc((size_t)n + 1))) vsnprintf(text, (size_t)n + 1, form, again);
    va_end(again);
    if (n < 0 || !text) return ERR;
    int done = waddnstr(w, text, -1);
    if (text != some) free(text);
    return done;
}

#define PRINT(w, before)                       \
    va_list args;                              \
    if (before) return ERR;                    \
    va_start(args, form);                      \
    int done = vw_printw(w, form, args);       \
    va_end(args);                              \
    return done

int wprintw(WINDOW *w, const char *form, ...) { PRINT(w, 0); }
int printw(const char *form, ...) { PRINT(stdscr, 0); }
int mvprintw(int y, int x, const char *form, ...) { PRINT(stdscr, wmove(stdscr, y, x) == ERR); }
int mvwprintw(WINDOW *w, int y, int x, const char *form, ...) { PRINT(w, wmove(w, y, x) == ERR); }

const char *unctrl(chtype c) {
    static char text[8];
    unsigned l = c & A_CHARTEXT;
    if (l < 32 || l == 127) snprintf(text, sizeof text, "^%c", (char)(l ^ 64));
    else if (l < 128) snprintf(text, sizeof text, "%c", (char)l);
    else snprintf(text, sizeof text, "~%c", (char)(l & 127));
    return text;
}

/* Keys */

/* One byte; -1: none in this time, -2: there won't be any. */
static int byte(int ms) {
    static unsigned char some[64];
    static int at, n;
    if (at < n) return some[at++];
    struct pollfd p = {STDIN_FILENO, POLLIN, 0};
    int is = ms < 0 ? 1 : poll(&p, 1, ms);
    if (is <= 0) return -1;
    do n = (int)read(STDIN_FILENO, some, sizeof some);
    while (n < 0 && errno == EINTR);
    at = 0;
    if (n <= 0) return n = 0, -2;
    return some[at++];
}

static const struct { const char *code; int key; } codes[] = {
    {"[A", KEY_UP}, {"[B", KEY_DOWN}, {"[C", KEY_RIGHT}, {"[D", KEY_LEFT}, {"[H", KEY_HOME}, {"[F", KEY_END}, {"[E", KEY_B2}, {"OA", KEY_UP}, {"OB", KEY_DOWN}, {"OC", KEY_RIGHT}, {"OD", KEY_LEFT},
    {"OH", KEY_HOME}, {"OF", KEY_END}, {"OM", KEY_ENTER}, {"[1~", KEY_HOME}, {"[2~", KEY_IC}, {"[3~", KEY_DC}, {"[4~", KEY_END}, {"[5~", KEY_PPAGE}, {"[6~", KEY_NPAGE}, {"[7~", KEY_HOME}, {"[8~", KEY_END},
    {"[Z", KEY_BTAB}, {"OP", KEY_F(1)}, {"OQ", KEY_F(2)}, {"OR", KEY_F(3)}, {"OS", KEY_F(4)}, {"[11~", KEY_F(1)}, {"[12~", KEY_F(2)}, {"[13~", KEY_F(3)}, {"[14~", KEY_F(4)}, {"[15~", KEY_F(5)}, {"[17~", KEY_F(6)},
    {"[18~", KEY_F(7)}, {"[19~", KEY_F(8)}, {"[20~", KEY_F(9)}, {"[21~", KEY_F(10)}, {"[23~", KEY_F(11)}, {"[24~", KEY_F(12)}, {"[1;2A", KEY_SR}, {"[1;2B", KEY_SF}, {"[1;2C", KEY_SRIGHT}, {"[1;2D", KEY_SLEFT},
};

int ungetch(int key) {
    if (backs == (int)(sizeof back / sizeof *back)) return ERR;
    back[backs++] = key;
    return OK;
}

/* Behind an Escape: a key, or it was that key alone. */
static int escape(void) {
    char code[12];
    int n = 0;
    while (n < (int)sizeof code - 1) {
        int c = byte(ESCDELAY);
        if (c < 0) break;
        code[n++] = (char)c, code[n] = 0;
        bool goes_on = n == 1 && (c == '[' || c == 'O');
        for (size_t i = 0; i < sizeof codes / sizeof *codes; i++) {
            if (!strcmp(code, codes[i].code)) return codes[i].key;
            goes_on |= !strncmp(code, codes[i].code, (size_t)n);
        }
        if (n > 1 && code[0] == '[' && (c < 0x40 || c > 0x7E)) goes_on = true;
        if (!goes_on) break;
    }
    /* A code that nobody knows is nothing; Alt and a letter are two keys. */
    if (n > 1) return -1;
    if (n == 1) ungetch((unsigned char)code[0]);
    return 27;
}

int wgetch(WINDOW *w) {
    if (!w) return ERR;
    wrefresh(w);
    if (backs) return back[--backs];
    int ms = w->_delay >= 0 ? w->_delay : half_delay ? half_delay * 100 : -1, c;
    do {
        c = byte(ms);
        if (c < 0) return ERR;
        if (c == 27 && w->_keypad) c = escape();
        else if (c == 127 && w->_keypad) c = KEY_BACKSPACE;
        else if (c == '\r' && returns) c = '\n';
    } while (c < 0);
    if (is_echo && c < 256) {
        waddch(w, (chtype)c);
        wrefresh(w);
    }
    return c;
}

int flushinp(void) {
    backs = 0;
    while (byte(0) >= 0) {}
    return OK;
}

int wgetnstr(WINDOW *w, char *text, int n) {
    if (!w || !text) return ERR;
    bool was_echo = is_echo;
    int at = 0, y = w->_cury, x = w->_curx, done = OK;
    if (n < 0) n = 1023;
    is_echo = false;
    for (;;) {
        int c = wgetch(w);
        if (c == ERR) {
            done = ERR;
            break;
        }
        if (c == '\n' || c == '\r' || c == KEY_ENTER) break;
        if (c == '\b' || c == 127 || c == KEY_BACKSPACE || c == KEY_LEFT || c == erasechar()) at -= at > 0;
        else if (c == killchar()) at = 0;
        else if (c < 256 && c >= 32 && at < n) text[at++] = (char)c;
        else beep();
        text[at] = 0;
        if (was_echo) {
            wmove(w, y, x);
            wclrtoeol(w);
            waddnstr(w, text, at);
        }
    }
    text[at] = 0;
    is_echo = was_echo;
    if (was_echo) waddch(w, '\n');
    return done;
}

const char *keyname(int key) {
    static char text[8];
    if (key >= KEY_F0 && key < KEY_F0 + 64) return snprintf(text, sizeof text, "F%d", key - KEY_F0), text;
    switch (key) {
    case KEY_UP: return "Up";
    case KEY_DOWN: return "Down";
    case KEY_LEFT: return "Left";
    case KEY_RIGHT: return "Right";
    case KEY_HOME: return "Home";
    case KEY_END: return "End";
    case KEY_BACKSPACE: return "Backspace";
    default: return key >= 0 && key < 256 ? unctrl((chtype)key) : "?";
    }
}
