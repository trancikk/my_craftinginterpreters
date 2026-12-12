//
// Created by mypa0215 on 12/10/2026.
//

#include "compiler.h"

#include <stdio.h>

#include "scanner.h"

void compile(const char *source) {
    initScanner(source);

    int line = -1;
    for (;;) {
        Token token = scanToken();
        if (token.line != line) {
            printf("%4d", token.line);
            line = token.line;
        } else {
            printf("   | ");
        }
        printf("%2d '%.*s'\n", token.tokenType, token.length, token.start);

        if (token.tokenType == TOKEN_EOF) break;
    }
}
