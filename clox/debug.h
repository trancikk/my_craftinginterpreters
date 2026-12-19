//
// Created by mypa0215 on 12/6/2026.
//

#ifndef CLOX_DEBUG_H
#define CLOX_DEBUG_H

#include "chunk.h"

void disassembleChunk(const Chunk *chunk, const char *name);

int disassembleInstruction(const Chunk *chunk, int offset);

#endif //CLOX_DEBUG_H
