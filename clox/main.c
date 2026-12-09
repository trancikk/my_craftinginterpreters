#include <stdio.h>
#include <stdlib.h>

#include "chunk.h"
#include "debug.h"

int main(void) {
    Chunk *chunk = malloc(sizeof(Chunk));
    initChunk(chunk);

    int constant = addConstant(chunk, 1.2);
    writeChunk(chunk, OP_CONSTANT, 1);
    writeChunk(chunk, constant, 1);
    writeChunk(chunk, OP_RETURN, 1);
    disassembleChunk(chunk, "test chunk");
    freeChunk(chunk);
    return 0;
}
