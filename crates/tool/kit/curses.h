/* A small curses for programs in Flyback's shell, and on every terminal that understands what xterm does. `flyback app cc ... -lcurses` puts it in.
   What it leaves out: pads, soft keys, wide characters in windows of their own, terminfo. Text is UTF-8.

   SPDX-License-Identifier: MIT-0
   Copyright 2026 tangowerk. Do with it whatever you like. */
#ifndef FLYBACK_CURSES_H
#define FLYBACK_CURSES_H

#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>

#ifdef __cplusplus
extern "C" {
#endif

#define FLYBACK_CURSES 1
#ifndef TRUE
#define TRUE 1
#define FALSE 0
#endif
#define OK 0
#define ERR (-1)

/* A letter (21 bits), its pair of colours (6) and how it looks (5). */
typedef unsigned int chtype;
typedef unsigned int attr_t;
typedef struct flyback_window WINDOW;
typedef struct flyback_screen SCREEN;

struct flyback_window {
    int _cury, _curx, _maxy, _maxx, _begy, _begx;
    attr_t _attrs;
    chtype _bkgd;
    bool _clear, _leave, _scroll, _keypad;
    int _delay, _top, _bottom;
    int _stride;
    chtype *_cells;
    unsigned char *_changed; /* rows, since they were last shown */
    WINDOW *_parent;
};

extern WINDOW *stdscr, *curscr, *newscr;
extern int LINES, COLS, COLORS, COLOR_PAIRS, TABSIZE, ESCDELAY;
extern char ttytype[];

#define A_CHARTEXT 0x001FFFFFu
#define A_COLOR 0x07E00000u
#define A_BOLD 0x08000000u
#define A_DIM 0x10000000u
#define A_UNDERLINE 0x20000000u
#define A_REVERSE 0x40000000u
#define A_BLINK 0x80000000u
#define A_STANDOUT A_REVERSE
#define A_NORMAL 0u
#define A_ATTRIBUTES (~A_CHARTEXT)
#define A_INVIS 0u
#define A_PROTECT 0u
#define A_ITALIC 0u
/* The letters below ACS_ are what they show already. */
#define A_ALTCHARSET 0u

#define COLOR_PAIR(n) (((chtype)(n) & 63u) << 21)
#define PAIR_NUMBER(a) ((int)(((a) & A_COLOR) >> 21))
#define COLOR_BLACK 0
#define COLOR_RED 1
#define COLOR_GREEN 2
#define COLOR_YELLOW 3
#define COLOR_BLUE 4
#define COLOR_MAGENTA 5
#define COLOR_CYAN 6
#define COLOR_WHITE 7

#define ACS_HLINE 0x2500u
#define ACS_VLINE 0x2502u
#define ACS_ULCORNER 0x250Cu
#define ACS_URCORNER 0x2510u
#define ACS_LLCORNER 0x2514u
#define ACS_LRCORNER 0x2518u
#define ACS_LTEE 0x251Cu
#define ACS_RTEE 0x2524u
#define ACS_TTEE 0x252Cu
#define ACS_BTEE 0x2534u
#define ACS_PLUS 0x253Cu
#define ACS_CKBOARD 0x2592u
#define ACS_BOARD 0x2591u
#define ACS_BLOCK 0x2588u
#define ACS_DIAMOND 0x25C6u
#define ACS_BULLET 0x00B7u
#define ACS_DEGREE 0x00B0u
#define ACS_PLMINUS 0x00B1u
#define ACS_LARROW 0x2190u
#define ACS_UARROW 0x2191u
#define ACS_RARROW 0x2192u
#define ACS_DARROW 0x2193u

#define KEY_MIN 0401
#define KEY_BREAK 0401
#define KEY_DOWN 0402
#define KEY_UP 0403
#define KEY_LEFT 0404
#define KEY_RIGHT 0405
#define KEY_HOME 0406
#define KEY_BACKSPACE 0407
#define KEY_F0 0410
#define KEY_F(n) (KEY_F0 + (n))
#define KEY_DC 0512
#define KEY_IC 0513
#define KEY_NPAGE 0522
#define KEY_PPAGE 0523
#define KEY_ENTER 0527
#define KEY_A1 0534
#define KEY_A3 0535
#define KEY_B2 0536
#define KEY_C1 0537
#define KEY_C3 0540
#define KEY_BTAB 0541
#define KEY_END 0550
#define KEY_SF 0520
#define KEY_SR 0521
#define KEY_SLEFT 0611
#define KEY_SRIGHT 0622
#define KEY_RESIZE 0632
#define KEY_MAX 0777

WINDOW *initscr(void);
SCREEN *newterm(const char *type, FILE *out, FILE *in);
int endwin(void);
bool isendwin(void);
int cbreak(void), nocbreak(void), raw(void), noraw(void), echo(void), noecho(void), nl(void), nonl(void), halfdelay(int tenths);
int curs_set(int how), beep(void), flash(void), flushinp(void), napms(int ms), baudrate(void);
int def_prog_mode(void), reset_prog_mode(void), def_shell_mode(void), reset_shell_mode(void), typeahead(int fd), mvcur(int oldy, int oldx, int y, int x);
char erasechar(void), killchar(void);
char *longname(void), *termname(void);
const char *unctrl(chtype ch), *keyname(int key);

bool has_colors(void), can_change_color(void);
int start_color(void), use_default_colors(void), init_pair(short pair, short ink, short paper), pair_content(short pair, short *ink, short *paper);

WINDOW *newwin(int rows, int columns, int y, int x), *subwin(WINDOW *w, int rows, int columns, int y, int x), *derwin(WINDOW *w, int rows, int columns, int y, int x), *dupwin(WINDOW *w);
int delwin(WINDOW *w), mvwin(WINDOW *w, int y, int x);
int wrefresh(WINDOW *w), wnoutrefresh(WINDOW *w), doupdate(void), redrawwin(WINDOW *w);
int touchwin(WINDOW *w), untouchwin(WINDOW *w), touchline(WINDOW *w, int from, int n);
int clearok(WINDOW *w, bool on), leaveok(WINDOW *w, bool on), scrollok(WINDOW *w, bool on), idlok(WINDOW *w, bool on), keypad(WINDOW *w, bool on), nodelay(WINDOW *w, bool on), notimeout(WINDOW *w, bool on), meta(WINDOW *w, bool on), intrflush(WINDOW *w, bool on);
void wtimeout(WINDOW *w, int ms);
int wsetscrreg(WINDOW *w, int top, int bottom), wscrl(WINDOW *w, int n);
int overlay(const WINDOW *from, WINDOW *to), overwrite(const WINDOW *from, WINDOW *to);

int wmove(WINDOW *w, int y, int x), waddch(WINDOW *w, chtype ch), waddnstr(WINDOW *w, const char *text, int n), winsch(WINDOW *w, chtype ch), wdelch(WINDOW *w), winsdelln(WINDOW *w, int n);
int werase(WINDOW *w), wclear(WINDOW *w), wclrtoeol(WINDOW *w), wclrtobot(WINDOW *w);
int wborder(WINDOW *w, chtype l, chtype r, chtype t, chtype b, chtype tl, chtype tr, chtype bl, chtype br), whline(WINDOW *w, chtype ch, int n), wvline(WINDOW *w, chtype ch, int n);
int wattron(WINDOW *w, attr_t a), wattroff(WINDOW *w, attr_t a), wattrset(WINDOW *w, attr_t a), wchgat(WINDOW *w, int n, attr_t a, short pair, const void *none);
int wbkgd(WINDOW *w, chtype ch);
void wbkgdset(WINDOW *w, chtype ch);
chtype winch(WINDOW *w);
int winnstr(WINDOW *w, char *text, int n);
int wprintw(WINDOW *w, const char *form, ...) __attribute__((format(printf, 2, 3)));
int vw_printw(WINDOW *w, const char *form, va_list args), printw(const char *form, ...) __attribute__((format(printf, 1, 2)));
int mvprintw(int y, int x, const char *form, ...) __attribute__((format(printf, 3, 4))), mvwprintw(WINDOW *w, int y, int x, const char *form, ...) __attribute__((format(printf, 4, 5)));
int wgetch(WINDOW *w), ungetch(int key), wgetnstr(WINDOW *w, char *text, int n);

#define vwprintw vw_printw
#define crmode cbreak
#define nocrmode nocbreak
#define getyx(w, y, x) ((void)((y) = (w)->_cury, (x) = (w)->_curx))
#define getmaxyx(w, y, x) ((void)((y) = (w)->_maxy, (x) = (w)->_maxx))
#define getbegyx(w, y, x) ((void)((y) = (w)->_begy, (x) = (w)->_begx))
#define getcury(w) ((w)->_cury)
#define getcurx(w) ((w)->_curx)
#define getmaxy(w) ((w)->_maxy)
#define getmaxx(w) ((w)->_maxx)
#define getbegy(w) ((w)->_begy)
#define getbegx(w) ((w)->_begx)
#define getattrs(w) ((w)->_attrs)
#define is_keypad(w) ((w)->_keypad)

#define waddstr(w, s) waddnstr(w, s, -1)
#define wgetstr(w, s) wgetnstr(w, s, -1)
#define winstr(w, s) winnstr(w, s, -1)
#define wechochar(w, c) (waddch(w, c) == ERR ? ERR : wrefresh(w))
#define wstandout(w) wattron(w, A_STANDOUT)
#define wstandend(w) wattrset(w, A_NORMAL)
#define wcolor_set(w, pair, none) wattrset(w, ((w)->_attrs & ~A_COLOR) | COLOR_PAIR(pair))
#define winsertln(w) winsdelln(w, 1)
#define wdeleteln(w) winsdelln(w, -1)
#define winsdel(w, n) winsdelln(w, n)
#define box(w, v, h) wborder(w, v, v, h, h, 0, 0, 0, 0)
#define scroll(w) wscrl(w, 1)

#define move(y, x) wmove(stdscr, y, x)
#define addch(c) waddch(stdscr, c)
#define addstr(s) waddnstr(stdscr, s, -1)
#define addnstr(s, n) waddnstr(stdscr, s, n)
#define echochar(c) wechochar(stdscr, c)
#define insch(c) winsch(stdscr, c)
#define delch() wdelch(stdscr)
#define insertln() winsertln(stdscr)
#define deleteln() wdeleteln(stdscr)
#define inch() winch(stdscr)
#define instr(s) winstr(stdscr, s)
#define innstr(s, n) winnstr(stdscr, s, n)
#define getch() wgetch(stdscr)
#define getstr(s) wgetnstr(stdscr, s, -1)
#define getnstr(s, n) wgetnstr(stdscr, s, n)
#define refresh() wrefresh(stdscr)
#define erase() werase(stdscr)
#define clear() wclear(stdscr)
#define clrtoeol() wclrtoeol(stdscr)
#define clrtobot() wclrtobot(stdscr)
#define attron(a) wattron(stdscr, a)
#define attroff(a) wattroff(stdscr, a)
#define attrset(a) wattrset(stdscr, a)
#define color_set(pair, none) wcolor_set(stdscr, pair, none)
#define chgat(n, a, pair, none) wchgat(stdscr, n, a, pair, none)
#define standout() wstandout(stdscr)
#define standend() wstandend(stdscr)
#define bkgd(c) wbkgd(stdscr, c)
#define bkgdset(c) wbkgdset(stdscr, c)
#define border(l, r, t, b, tl, tr, bl, br) wborder(stdscr, l, r, t, b, tl, tr, bl, br)
#define hline(c, n) whline(stdscr, c, n)
#define vline(c, n) wvline(stdscr, c, n)
#define timeout(ms) wtimeout(stdscr, ms)
#define setscrreg(t, b) wsetscrreg(stdscr, t, b)
#define scrl(n) wscrl(stdscr, n)

#define FLYBACK_AT(w, y, x, does) (wmove(w, y, x) == ERR ? ERR : (does))
#define mvwaddch(w, y, x, c) FLYBACK_AT(w, y, x, waddch(w, c))
#define mvwaddstr(w, y, x, s) FLYBACK_AT(w, y, x, waddnstr(w, s, -1))
#define mvwaddnstr(w, y, x, s, n) FLYBACK_AT(w, y, x, waddnstr(w, s, n))
#define mvwinsch(w, y, x, c) FLYBACK_AT(w, y, x, winsch(w, c))
#define mvwdelch(w, y, x) FLYBACK_AT(w, y, x, wdelch(w))
#define mvwinch(w, y, x) (wmove(w, y, x) == ERR ? (chtype)ERR : winch(w))
#define mvwinnstr(w, y, x, s, n) FLYBACK_AT(w, y, x, winnstr(w, s, n))
#define mvwgetch(w, y, x) FLYBACK_AT(w, y, x, wgetch(w))
#define mvwgetstr(w, y, x, s) FLYBACK_AT(w, y, x, wgetnstr(w, s, -1))
#define mvwgetnstr(w, y, x, s, n) FLYBACK_AT(w, y, x, wgetnstr(w, s, n))
#define mvwhline(w, y, x, c, n) FLYBACK_AT(w, y, x, whline(w, c, n))
#define mvwvline(w, y, x, c, n) FLYBACK_AT(w, y, x, wvline(w, c, n))
#define mvwchgat(w, y, x, n, a, pair, none) FLYBACK_AT(w, y, x, wchgat(w, n, a, pair, none))
#define mvaddch(y, x, c) mvwaddch(stdscr, y, x, c)
#define mvaddstr(y, x, s) mvwaddstr(stdscr, y, x, s)
#define mvaddnstr(y, x, s, n) mvwaddnstr(stdscr, y, x, s, n)
#define mvinsch(y, x, c) mvwinsch(stdscr, y, x, c)
#define mvdelch(y, x) mvwdelch(stdscr, y, x)
#define mvinch(y, x) mvwinch(stdscr, y, x)
#define mvinnstr(y, x, s, n) mvwinnstr(stdscr, y, x, s, n)
#define mvgetch(y, x) mvwgetch(stdscr, y, x)
#define mvgetstr(y, x, s) mvwgetstr(stdscr, y, x, s)
#define mvgetnstr(y, x, s, n) mvwgetnstr(stdscr, y, x, s, n)
#define mvhline(y, x, c, n) mvwhline(stdscr, y, x, c, n)
#define mvvline(y, x, c, n) mvwvline(stdscr, y, x, c, n)
#define mvchgat(y, x, n, a, pair, none) mvwchgat(stdscr, y, x, n, a, pair, none)

#ifdef __cplusplus
}
#endif
#endif
