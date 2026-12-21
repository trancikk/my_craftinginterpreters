//
// Created by mypa0215 on 12/10/2026.
//

#include <stdio.h>
#include <stdlib.h>

#include "compiler.h"
#include "scanner.h"
#include "common.h"
#include "debug.h"
#include "object.h"

static Parser parser;
static Chunk *compilingChunk;

static Chunk *currentChunk() {
    return compilingChunk;
}

static void errorAt(const Token *token, const char *message) {
    if (parser.panicMode) return;

    parser.panicMode = true;
    fprintf(stderr, "[line %d] Error", token->line);

    if (token->tokenType == TOKEN_EOF) {
        fprintf(stderr, " at end");
    } else if (token->tokenType == TOKEN_ERROR) {
    } else {
        fprintf(stderr, " at '%.*s'", token->length, token->start);
    }

    fprintf(stderr, ": %s\n", message);
    parser.hadError = true;
}

static void error(const char *messge) {
    errorAt(&parser.previous, messge);
}

static void errorAtCurrent(const char *messge) {
    errorAt(&parser.current, messge);
}

static void advance() {
    parser.previous = parser.current;

    for (;;) {
        parser.current = scanToken();
        if (parser.current.tokenType != TOKEN_ERROR) break;

        errorAtCurrent(parser.current.start);
    }
}

static void consume(const TokenType type, const char *message) {
    if (parser.current.tokenType == type) {
        advance();
        return;
    }
    errorAtCurrent(message);
}

static void emitByte(uint8_t byte) {
    writeChunk(currentChunk(), byte, parser.previous.line);
}

static void emitBytes(const uint8_t byte1, const uint8_t byte2) {
    emitByte(byte1);
    emitByte(byte2);
}

static void emitReturn() {
    emitByte(OP_RETURN);
}

static void endCompiler() {
    emitReturn();

#ifdef DEBUG_PRINT_CODE
    if (!parser.hadError) {
        disassembleChunk(currentChunk(), "code");
    }
#endif
}

static void emitConstant(const Value value) {
    writeConstant(currentChunk(), value, parser.current.line);
}

static ParseRule *getRule(const TokenType type);

static void expression();

static void parsePrecedence(Precedence precedence);

static void parsePrecedence(const Precedence precedence) {
    advance();
    const ParseFn prefixRule = getRule(parser.previous.tokenType)->prefix;
    if (prefixRule == NULL) {
        error("Expect expression.");
        return;
    }
    prefixRule();

    while (precedence <= getRule(parser.current.tokenType)->precedence) {
        advance();
        const ParseFn infixRule = getRule(parser.previous.tokenType)->infix;
        infixRule();
    }
}

static void number() {
    const double value = strtod(parser.previous.start, NULL);
    emitConstant(NUMBER_VAL(value));
}

static void expression() {
    parsePrecedence(PREC_ASSIGNMENT);
}

static void grouping() {
    expression();
    consume(TOKEN_RIGHT_PAREN, "Expect ')' after expression");
}

static void unary() {
    const TokenType operatorType = parser.previous.tokenType;

    parsePrecedence(PREC_UNARY);

    switch (operatorType) {
        case TOKEN_MINUS: emitByte(OP_NEGATE);
            break;
        case TOKEN_BANG:
            emitByte(OP_NOT);
            break;
        default: return;
    }
}

static void binary() {
    const TokenType operatorType = parser.previous.tokenType;
    const ParseRule *rule = getRule(operatorType);
    parsePrecedence((Precedence) rule->precedence + 1);

    switch (operatorType) {
        case TOKEN_PLUS:
            emitByte(OP_ADD);
            break;
        case TOKEN_MINUS:
            emitByte(OP_SUBSTRACT);
            break;
        case TOKEN_STAR:
            emitByte(OP_MULTIPLY);
            break;
        case TOKEN_SLASH:
            emitByte(OP_DIVIDE);
            break;
        case TOKEN_EQUAL_EQUAL:
            emitByte(OP_EQUAL);
            break;
        case TOKEN_BANG_EQUAL:
            emitBytes(OP_EQUAL, OP_NOT);
            break;
        case TOKEN_GREATER:
            emitByte(OP_GREATER);
            break;
        case TOKEN_GREATER_EQUAL:
            // a >= b === ! (a < b)
            emitBytes(OP_LESS, OP_NOT);
            break;
        case TOKEN_LESS:
            emitByte(OP_LESS);
            break;
        case TOKEN_LESS_EQUAL:
            emitBytes(OP_GREATER, OP_NOT);
            break;
        default: return;
    }
}

static void literal() {
    switch (parser.previous.tokenType) {
        case TOKEN_FALSE: emitByte(OP_FALSE);
            break;
        case TOKEN_NIL: emitByte(OP_NIL);
            break;
        case TOKEN_TRUE: emitByte(OP_TRUE);
            break;
        default: return;
    }
}

static void string() {
    emitConstant(OBJ_VAL(copyString(parser.previous.start +1, parser.previous.length - 2)));
}

static ParseRule rules[] = {
    [TOKEN_LEFT_PAREN] = {.prefix = grouping, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_RIGHT_PAREN] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_LEFT_BRACE] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_RIGHT_BRACE] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_COMMA] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_DOT] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_MINUS] = {.prefix = unary, .infix = binary, .precedence = PREC_TERM},
    [TOKEN_PLUS] = {.prefix = NULL, .infix = binary, .precedence = PREC_TERM},
    [TOKEN_SEMICOLON] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_SLASH] = {.prefix = NULL, .infix = binary, .precedence = PREC_FACTOR},
    [TOKEN_STAR] = {.prefix = NULL, .infix = binary, .precedence = PREC_FACTOR},
    [TOKEN_BANG] = {.prefix = unary, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_BANG_EQUAL] = {.prefix = NULL, .infix = binary, .precedence = PREC_EQUALITY},
    [TOKEN_EQUAL] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_EQUAL_EQUAL] = {.prefix = NULL, .infix = binary, .precedence = PREC_EQUALITY},
    [TOKEN_GREATER] = {.prefix = NULL, .infix = binary, .precedence = PREC_EQUALITY},
    [TOKEN_GREATER_EQUAL] = {.prefix = NULL, .infix = binary, .precedence = PREC_EQUALITY},
    [TOKEN_LESS] = {.prefix = NULL, .infix = binary, .precedence = PREC_EQUALITY},
    [TOKEN_LESS_EQUAL] = {.prefix = NULL, .infix = binary, .precedence = PREC_EQUALITY},
    [TOKEN_IDENTIFIER] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_STRING] = {.prefix = string, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_NUMBER] = {.prefix = number, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_AND] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_CLASS] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_ELSE] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_FALSE] = {.prefix = literal, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_FOR] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_FUN] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_IF] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_NIL] = {.prefix = literal, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_OR] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_PRINT] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_RETURN] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_SUPER] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_THIS] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_TRUE] = {.prefix = literal, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_VAR] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_WHILE] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_ERROR] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
    [TOKEN_EOF] = {.prefix = NULL, .infix = NULL, .precedence = PREC_NONE},
};

static ParseRule *getRule(const TokenType type) {
    return &rules[type];
}

bool compile(const char *source, Chunk *chunk) {
    initScanner(source);
    compilingChunk = chunk;

    parser.hadError = false;
    parser.panicMode = false;

    advance();
    expression();
    consume(TOKEN_EOF, "Expect end of expression");
    endCompiler();
    // int line = -1;
    // for (;;) {
    //     Token token = scanToken();
    //     if (token.line != line) {
    //         printf("%4d", token.line);
    //         line = token.line;
    //     } else {
    //         printf("   | ");
    //     }
    //     printf("%2d '%.*s'\n", token.tokenType, token.length, token.start);
    //
    //     if (token.tokenType == TOKEN_EOF) break;
    // }

    return !parser.hadError;
}
