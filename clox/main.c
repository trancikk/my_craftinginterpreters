#include <stdio.h>
#include <stdlib.h>

#include "chunk.h"
#include "vm.h"

static void repl() {
    char line[1024];
    for (;;) {
        printf("> ");

        if (!fgets(line, sizeof(line), stdin)) {
            printf("\n");
            break;
        }
        interpret(line);
    }
}

static char *readFile(const char *path) {
    FILE *file = fopen(path, "rb");
    if (file == NULL) {
        fprintf(stderr, "Could not open file \"%s\".\n", path);
        exit(74);
    }
    fseek(file, 0L, SEEK_END);
    const size_t fileSize = ftell(file);
    rewind(file);

    const auto buffer = (char *) malloc(fileSize + 1);
    if (buffer == NULL) {
        fprintf(stderr, "Not enough memory to read \"%s\".\n", path);
        exit(74);
    }
    const size_t bytesRead = fread(buffer, sizeof(char), fileSize, file);
    if (bytesRead < fileSize) {
        fprintf(stderr, "Could not read file \"%s\".\n", path);
    }
    buffer[bytesRead] = '\0';

    fclose(file);
    return buffer;
}

static void runFile(const char *path) {
    char *source = readFile(path);
    const InterpretResult result = interpret(source);
    free(source);

    if (result == INTERPRET_COMPILER_ERROR) exit(65);
    if (result == INTERPRET_RUNTIME_ERROR) exit(70);
}

int main(const int argc, const char *argv[]) {
    initVM();

    if (argc == 1) {
        repl();
    } else if (argc == 2) {
        runFile(argv[1]);
    } else {
        fprintf(stderr, "Usage: clox [path]\n");
        exit(64);
    }
    // Chunk *chunk = malloc(sizeof(Chunk));
    // initChunk(chunk);
    //
    // int constant = addConstant(chunk, 1.2);
    // writeChunk(chunk, OP_CONSTANT, 1);
    // writeChunk(chunk, constant, 1);
    // writeConstant(chunk, 2.2, 1);
    // for (int i = 0; i < 300; i++) {
    //     writeConstant(chunk, 1.2 + i, 1);
    // }

    // writeConstant(chunk, 3.4, 2);
    // writeChunk(chunk, OP_ADD, 2);
    // writeConstant(chunk, 5.6, 2);
    // writeChunk(chunk, OP_DIVIDE, 2);
    // writeChunk(chunk, OP_NEGATE, 1);
    // writeChunk(chunk, OP_RETURN, 1);

    // disassembleChunk(chunk, "test chunk");
    return 0;
}
