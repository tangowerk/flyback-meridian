/* What the small curses makes of a screen: scripts/app_test.py plays the terminal. */
#include <curses.h>
#include <string.h>

int main(void) {
    char name[20] = "";
    initscr();
    cbreak();
    noecho();
    keypad(stdscr, TRUE);
    start_color();
    init_pair(1, COLOR_YELLOW, COLOR_BLUE);
    mvprintw(0, 0, "%dx%d", COLS, LINES);
    mvaddstr(2, 4, "under the window");
    refresh();
    WINDOW *w = newwin(5, 20, 1, 2);
    box(w, 0, 0);
    wattron(w, COLOR_PAIR(1) | A_BOLD);
    mvwaddstr(w, 1, 2, "a window");
    wattroff(w, COLOR_PAIR(1) | A_BOLD);
    wrefresh(w);
    int key = getch();
    mvprintw(7, 0, "%s", key == KEY_UP ? "up" : key == KEY_F(5) ? "F5" : "other");
    delwin(w);
    touchwin(stdscr);
    refresh();
    echo();
    mvaddstr(8, 0, "Name? ");
    getnstr(name, 10);
    mvprintw(9, 0, "<%s> %d", name, (int)strlen(name));
    timeout(50);
    mvaddstr(10, 0, getch() == ERR ? "nothing" : "something");
    refresh();
    timeout(-1);
    getch();
    endwin();
    puts("bye");
    return 3;
}
