//
// Created by mypa0215 on 12/6/2026.
//

#include <stdlib.h>
#include "chunk.h"
#include "memory.h"


void initChunk(Chunk* chunk) {
    chunk->count = 0;
    chunk->capacity = 0;
    chunk->code = NULL;
}

void writeChunk(Chunk* chunk, uint8_t byte) {
    if (chunk->capacity < chunk->count + 1) {
        int old_capacity = chunk->capacity;
        chunk->capacity = GROW_CAPACITY(old_capacity);
        // chunk->code = ;

    }

    chunk->code[chunk->count] = byte;
    chunk->count++;
}