#include <stdio.h>
#include <stdlib.h>

#include "chunk.h"
#include "vm.h"

int main(void) {
    initVM();
    Chunk *chunk = malloc(sizeof(Chunk));
    initChunk(chunk);

    int constant = addConstant(chunk, 1.2);
    writeChunk(chunk, OP_CONSTANT, 1);
    writeChunk(chunk, constant, 1);
    writeConstant(chunk, 2.2, 1);
    // for (int i = 0; i < 300; i++) {
    //     writeConstant(chunk, 1.2 + i, 1);
    // }

    writeConstant(chunk, 3.4, 2);
    writeChunk(chunk, OP_ADD, 2);
    writeConstant(chunk, 5.6, 2);
    writeChunk(chunk, OP_DIVIDE, 2);
    writeChunk(chunk, OP_NEGATE, 1);
    writeChunk(chunk, OP_RETURN, 1);

    // disassembleChunk(chunk, "test chunk");
    interpret(chunk);
    freeVM();
    freeChunk(chunk);
    return 0;
}
