/* What Rogue needs to know of the system it runs on. Included before each of its files (flags.txt).
   SPDX-License-Identifier: BSD-3-Clause
   Copyright (C) 2026 tangowerk; under the conditions of LICENSE.TXT */
#ifndef ROGUE_BEAM_H
#define ROGUE_BEAM_H

#include <curses.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

/* All games count, not only the best one of each user: there is one user. */
#define ALLSCORES 1
#define SCOREFILE beam_score()

#undef refresh
#define refresh() beam_refresh()

extern bool is_plain;
extern int beam_refresh(void);
extern char *beam_score(void);
extern char beam_enter(void);
extern void beam_licence(void);
extern void keep_game(void), forget_game(void);

#endif
