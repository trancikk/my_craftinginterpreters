#include <stdio.h>
#include <stdlib.h>

#include "chunk.h"

int main(void) {
    Chunk *chunk = malloc(sizeof(Chunk));
    initChunk(chunk);
    writeChunk(chunk, 'f');
    printf("Hello, World!\n");
    printf("%d", chunk->capacity);
    return 0;
}
