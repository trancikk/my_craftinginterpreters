//
// Created by mypa0215 on 12/20/2026.
//


#include <string.h>

#include "object.h"

#include <stdio.h>

#include "memory.h"
#include "vm.h"

#define ALLOCATE_OBJ(type, objectType) \
    (type*) allocateObject(sizeof(type), objectType)

static Obj *allocateObject(const size_t size, const ObjType type) {
    const auto object = (Obj *) reallocate(NULL, 0, size);
    object->type = type;
    object->next = vm.objects;
    return object;
}

static ObjString *allocateString(char *chars, const int lenght) {
    const auto string = ALLOCATE_OBJ(ObjString, OBJ_STRING);
    string->length = lenght;
    string->chars = chars;
    return string;
}

ObjString *copyString(const char *chars, const int length) {
    const auto heapChars = ALLOCATE(char, length + 1);
    memcpy(heapChars, chars, length);
    heapChars[length] = '\0';
    return allocateString(heapChars, length);
}

ObjString *takeString(char *chars, const int lenght) {
    return allocateString(chars, lenght);
}

void printObject(const Value value) {
    switch (OBJ_TYPE(value)) {
        case OBJ_STRING:
            printf("%s", AS_CSTRING(value));
    }
}
