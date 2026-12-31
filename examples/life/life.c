/* Life, by John Conway: cells with two or three neighbours live on, and three neighbours make a new one.
   Space stops it, arrows and Enter then set cells, n is one step, r begins anew, + and - change the speed, q ends.

   An example of a program with the whole screen (curses).

   SPDX-License-Identifier: MIT-0
   Copyright 2026 tangowerk */
#include <curses.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

/* A place of the screen has two cells, one above the other: so they are about square. */
enum { MOST_ROWS = 200, MOST_COLUMNS = 400 };
static unsigned char now[MOST_ROWS][MOST_COLUMNS], next[MOST_ROWS][MOST_COLUMNS];
static int rows, columns;

static void anew(void) {
    for (int y = 0; y < rows; y++)
        for (int x = 0; x < columns; x++) now[y][x] = rand() % 4 == 0;
}

/* How many live, and how old each is. What leaves on one side comes in on the other. */
static int step(void) {
    int all = 0;
    for (int y = 0; y < rows; y++)
        for (int x = 0; x < columns; x++) {
            int n = 0;
            for (int i = -1; i <= 1; i++)
                for (int j = -1; j <= 1; j++) n += (i || j) && now[(y + i + rows) % rows][(x + j + columns) % columns];
            next[y][x] = n == 3 || (n == 2 && now[y][x]) ? now[y][x] + (now[y][x] < 250) : 0;
            all += next[y][x] > 0;
        }
    memcpy(now, next, sizeof now);
    return all;
}

static int colour(int age) { return !age ? 0 : age < 3 ? 1 : age < 20 ? 2 : 3; }

static void draw(long steps, int all, bool stopped) {
    for (int y = 0; y + 1 < rows; y += 2)
        for (int x = 0; x < columns; x++) {
            int up = colour(now[y][x]), down = colour(now[y + 1][x]);
            /* The upper half has the ink, the lower half the paper. */
            mvaddch(y / 2, x, (up || down ? (chtype)0x2580 : ' ') | COLOR_PAIR(up * 4 + down));
        }
    attrset(A_REVERSE);
    mvprintw(LINES - 1, 0, " %ld steps, %d cells ", steps, all);
    attrset(A_NORMAL);
    addstr(stopped ? " Space goes on, Enter sets, q ends" : " Space stops, r begins anew, q ends");
    clrtoeol();
}

int main(void) {
    static const short colours[] = {COLOR_BLACK, COLOR_YELLOW, COLOR_GREEN, COLOR_CYAN};
    long steps = 0;
    int wait = 100, all = 0, y = 0, x = 0;
    bool stopped = false;

    srand((unsigned)time(NULL));
    initscr();
    raw();
    noecho();
    keypad(stdscr, TRUE);
    start_color();
    for (short i = 1; i < 16; i++) init_pair(i, colours[i / 4], colours[i % 4]);
    rows = (LINES - 1) * 2 < MOST_ROWS ? (LINES - 1) * 2 : MOST_ROWS;
    columns = COLS < MOST_COLUMNS ? COLS : MOST_COLUMNS;
    y = rows / 2, x = columns / 2;
    anew();
    for (;;) {
        curs_set(stopped);
        draw(steps, all, stopped);
        move(y / 2, x);
        timeout(stopped ? -1 : wait);
        int key = getch();
        switch (key) {
        case 'q': case 3: case 27: endwin(); return 0;
        case ' ': stopped = !stopped; break;
        case 'r': anew(); steps = 0; break;
        case '+': wait = wait > 20 ? wait / 2 : 10; break;
        case '-': wait = wait < 1000 ? wait * 2 : 2000; break;
        case KEY_UP: y = (y + rows - 1) % rows; break;
        case KEY_DOWN: y = (y + 1) % rows; break;
        case KEY_LEFT: x = (x + columns - 1) % columns; break;
        case KEY_RIGHT: x = (x + 1) % columns; break;
        case '\n': now[y][x] = !now[y][x]; break;
        }
        if (key == 'n' || (key == ERR && !stopped)) all = step(), steps++;
    }
}
