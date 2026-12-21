//
// Created by mypa0215 on 12/20/2026.
//

#ifndef CLOX_OBJECT_H
#define CLOX_OBJECT_H

#include "value.h"

typedef enum {
    OBJ_STRING,
} ObjType;

struct Obj {
    ObjType type;
    Obj *next;
};

struct ObjString {
    Obj obj;
    int length;
    char *chars;
};

#define OBJ_TYPE(value) (AS_OBJ(value)->type)
#define IS_STRING(value) isObjType(value, OBJ_STRING)
#define AS_STRING(value) ((ObjString*) AS_OBJ(value))
#define AS_CSTRING(value) (((ObjString*) AS_OBJ(value))->chars)

static inline bool isObjType(const Value value, const ObjType type) {
    return IS_OBJ(value) && AS_OBJ(value)->type == type;
}

ObjString *copyString(const char *chars, int length);

ObjString *takeString(char *chars, int lenght);

void printObject(Value value);

#endif //CLOX_OBJECT_H
