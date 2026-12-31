/* The part between Rogue and the system, in place of mdport.c: keys, colours, where its files are. Everything that a Unix of 1985 had and nobody needs
   here (other users, the load, being stopped) does nothing.
   SPDX-License-Identifier: BSD-3-Clause
   Copyright (C) 2026 tangowerk; under the conditions of LICENSE.TXT */
#include "rogue.h"
#include "extern.h"
#include <stdio.h>
#include <sys/stat.h>
#include <time.h>
#include <pwd.h>

#ifndef CTRL
#define CTRL(c) ((c) & 31)
#endif

/* No map is on the screen: no colours. */
bool is_plain = FALSE;

__asm__(".section .rodata\nlicence_text: .incbin \"LICENSE.TXT\"\n.byte 0\n.text\n");
extern const char licence_text[];

void beam_licence(void) { fputs(licence_text, stdout); }

/* Files */

char *md_gethomedir(void)
{
    static char folder[MAXSTR];
    const char *home = getenv("HOME");
    size_t n;

    if (!home || !*home || strlen(home) > sizeof folder - 40)
        home = ".";
    snprintf(folder, sizeof folder, "%s/", home);
    n = strlen(folder);
    if (n > 1 && folder[n - 2] == '/')
        folder[n - 1] = 0;
    return folder;
}

char *beam_score(void)
{
    static char name[MAXSTR + 20];

    snprintf(name, sizeof name, "%srogue.scores", md_gethomedir());
    return name;
}

int md_unlink(char *file) { return unlink(file); }
int md_unlink_open_file(char *file, FILE *open) { return (void)open, unlink(file); }
int md_chmod(char *file, int mode) { return chmod(file, mode); }

/* People */

char *md_getusername(void)
{
    char *name = getenv("USER");

    return name && *name ? name : "Rodney";
}

char *md_getrealname(int uid) { return (void)uid, md_getusername(); }
int md_getuid(void) { return (int)getuid(); }
int md_getpid(void) { return (int)getpid(); }
void md_normaluser(void) {}
int md_shellescape(void) { return printf("The shell is where you came from: S saves the game, and rogue goes on with it.\n"), 0; }

/* The terminal */

void md_init(void) { ESCDELAY = 30; }
int md_hasclreol(void) { return TRUE; }
void md_raw_standout(void) { fputs("\033[7m", stdout); }
void md_raw_standend(void) { fputs("\033[0m", stdout); }
int md_erasechar(void) { return erasechar(); }
int md_killchar(void) { return killchar(); }
int md_dsuspchar(void) { return 0; }
int md_setdsuspchar(int c) { return (void)c, 0; }
int md_suspchar(void) { return 0; }
int md_setsuspchar(int c) { return (void)c, 0; }
void md_sleep(int seconds) { sleep((unsigned)seconds); }
void md_onsignal_default(void) {}
void md_onsignal_exit(void) {}
void md_onsignal_autosave(void) {}
void md_ignoreallsignals(void) {}
void md_tstphold(void) {}
void md_tstpresume(void) {}
void md_tstpsignal(void) {}
void md_start_checkout_timer(int seconds) { (void)seconds; }
void md_stop_checkout_timer(void) {}

/* What Enter does: down the stairs, or up with the amulet; elsewhere a look around. */
char beam_enter(void)
{
    if (chat(hero.y, hero.x) != STAIRS && flat(hero.y, hero.x) != STAIRS)
        return 's';
    return amulet ? '<' : '>';
}

/* Colours, about as on a PC of 1984 */

enum { BROWN = 1, GREEN, YELLOW, WHITE, RED, MAGENTA, CYAN };

static attr_t colour(chtype letter)
{
    if (letter >= 'A' && letter <= 'Z')
        return COLOR_PAIR(RED) | A_BOLD;
    switch (letter) {
    case '|': case '-': return COLOR_PAIR(BROWN);
    case FLOOR: return COLOR_PAIR(GREEN);
    case PASSAGE: return COLOR_PAIR(WHITE);
    case DOOR: return COLOR_PAIR(YELLOW) | A_BOLD;
    case PLAYER: return COLOR_PAIR(WHITE) | A_BOLD;
    case TRAP: return COLOR_PAIR(RED);
    case STAIRS: return COLOR_PAIR(GREEN) | A_BOLD;
    case GOLD: return COLOR_PAIR(YELLOW) | A_BOLD;
    case FOOD: return COLOR_PAIR(GREEN) | A_BOLD;
    case POTION: case RING: case STICK: return COLOR_PAIR(MAGENTA) | A_BOLD;
    case SCROLL: case WEAPON: case ARMOR: case MAGIC: return COLOR_PAIR(CYAN) | A_BOLD;
    case AMULET: return COLOR_PAIR(WHITE) | A_BOLD;
    default: return A_NORMAL;
    }
}

int beam_refresh(void)
{
    static bool is_begun = FALSE;
    int x, y, was_y, was_x;

    if (!is_begun) {
        is_begun = TRUE;
        start_color();
        init_pair(BROWN, COLOR_YELLOW, COLOR_BLACK);
        init_pair(GREEN, COLOR_GREEN, COLOR_BLACK);
        init_pair(YELLOW, COLOR_YELLOW, COLOR_BLACK);
        init_pair(WHITE, COLOR_WHITE, COLOR_BLACK);
        init_pair(RED, COLOR_RED, COLOR_BLACK);
        init_pair(MAGENTA, COLOR_MAGENTA, COLOR_BLACK);
        init_pair(CYAN, COLOR_CYAN, COLOR_BLACK);
    }
    getyx(stdscr, was_y, was_x);
    for (y = 1; !is_plain && y < STATLINE; y++)
        for (x = 0; x < COLS; x++) {
            chtype c = mvinch(y, x);

            chgat(1, (c & A_REVERSE) | (colour(c & A_CHARTEXT) & ~A_COLOR), PAIR_NUMBER(colour(c & A_CHARTEXT)), NULL);
        }
    wmove(stdscr, was_y, was_x);
    return wrefresh(stdscr);
}

/* Keys: arrows go one step, those between them (Home, End, Page Up and Down) in a slant, as on the numbers of a keyboard. Whoever plays with a controller has
   Enter for what there is to do: down the stairs, or a look around. */
int md_readchar(void)
{
    int c;

    beam_refresh();
    for (;;) {
        c = wgetch(stdscr);
        switch (c) {
        /* Nobody is there, and nobody will come. The game was saved. */
        case ERR: endwin(); exit(1);
        case KEY_UP: return 'k';
        case KEY_DOWN: return 'j';
        case KEY_LEFT: return 'h';
        case KEY_RIGHT: return 'l';
        case KEY_HOME: case KEY_A1: return 'y';
        case KEY_PPAGE: case KEY_A3: return 'u';
        case KEY_END: case KEY_C1: return 'b';
        case KEY_NPAGE: case KEY_C3: return 'n';
        case KEY_SR: return 'K';
        case KEY_SF: return 'J';
        case KEY_SLEFT: return 'H';
        case KEY_SRIGHT: return 'L';
        case KEY_B2: return 's';
        case KEY_F(1): return '?';
        case KEY_BACKSPACE: return '\b';
        case KEY_ENTER: return '\n';
        default:
            if (c < 256)
                return c;
        }
    }
}
