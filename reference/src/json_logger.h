#ifndef JSON_LOGGER_H
#define JSON_LOGGER_H

#include <stdio.h>
#include "walk.h"

/* Incremental JSON manifest state used by extraction callbacks. */

typedef struct
{
    FILE *fp;
    int first;

} JsonLogger;

int
json_logger_begin(
        JsonLogger *logger,
        const char *filename,
        const char *image);

void
json_logger_record(
        JsonLogger *logger,
        const HFSNode *node,
        const char *destination,
        int extracted,
        unsigned long extracted_data,
        unsigned long extracted_resource,
        const char *data_file,
        const char *resource_file,
        int data_exists,
        int resource_exists);

void
json_logger_end(
        JsonLogger *logger);

#endif


/*end of json_logger.h*/