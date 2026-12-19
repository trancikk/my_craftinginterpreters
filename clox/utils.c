//
// Created by mypa0215 on 12/17/2026.
//

#include "utils.h"

char *addChar(char *string, const char c) {
    char *start = string;
    while (*string++);

    *(string - 1) = c;
    *string = '\0';
    return start;
}