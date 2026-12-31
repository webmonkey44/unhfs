#include "json_logger.h"
#include "macroman.h"

#include <stdio.h>
#include <string.h>

/*
 * Streaming extraction manifest writer.  Records are emitted as callbacks
 * discover files, so the logger tracks whether a comma is needed and closes
 * the JSON document even when the tree contains zero extracted files.
 */

#define json_escape json_escape_to

int
json_logger_begin(
        JsonLogger *logger,
        const char *filename,
        const char *image)
{
    memset(logger,0,sizeof(*logger));

    logger->fp=fopen(filename,"w");

    if(!logger->fp)
        return -1;

    logger->first=1;

    fprintf(logger->fp,"{\n");
    fprintf(logger->fp,"  \"image\":\"");

    json_escape(logger->fp,image);

    fprintf(logger->fp,"\",\n");
    fprintf(logger->fp,"  \"files\":[\n");

    return 0;
}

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
        int resource_exists)
{
    FILE *fp;

    if (!logger || !logger->fp)
        return;

    fp = logger->fp;

    if (!logger->first)
        fprintf(fp, ",\n");

    logger->first = 0;

    fprintf(fp, "    {\n");

    fprintf(fp, "      \"hfs_path\":\"");
    json_escape(fp, node->mac_path);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"unix_path\":\"");
    json_escape(fp, node->unix_path);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"output\":\"");
    json_escape(fp, destination);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"data_file\":\"");
    json_escape(fp, data_file);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"resource_file\":\"");
    json_escape(fp, resource_file);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"filename\":\"");
    json_escape(fp, node->macos_filename);
    fprintf(fp, "\",\n");
    fprintf(fp, "      \"name_hex\":\"%s\",\n", node->name_hex);

    fprintf(fp, "      \"type\":\"");
    json_escape(fp, node->type);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"creator\":\"");
    json_escape(fp, node->creator);
    fprintf(fp, "\",\n");

    fprintf(fp, "      \"expected\":{\n");
    fprintf(fp,
            "        \"data\":%lu,\n",
            (unsigned long)node->data_size);
    fprintf(fp,
            "        \"resource\":%lu\n",
            (unsigned long)node->resource_size);
    fprintf(fp, "      },\n");

    fprintf(fp, "      \"actual\":{\n");
    fprintf(fp,
            "        \"data\":%lu,\n",
            extracted_data);
    fprintf(fp,
            "        \"resource\":%lu\n",
            extracted_resource);
    fprintf(fp, "      },\n");

    fprintf(fp, "      \"exists\":{\n");
    fprintf(fp,
            "        \"data\":%s,\n",
            data_exists ? "true" : "false");
    fprintf(fp,
            "        \"resource\":%s\n",
            resource_exists ? "true" : "false");
    fprintf(fp, "      },\n");

    fprintf(fp,
            "      \"directory\":%s,\n",
            node->directory ? "true" : "false");

    fprintf(fp,
            "      \"success\":%s\n",
            extracted ? "true" : "false");

    fprintf(fp, "    }");
}

void
json_logger_end(
        JsonLogger *logger)
{
    if(!logger)
        return;

    if(!logger->fp)
        return;

    fprintf(logger->fp,"\n");
    fprintf(logger->fp,"  ]\n");
    fprintf(logger->fp,"}\n");

    fclose(logger->fp);

    logger->fp=NULL;
}

/*end of json_logger.c*/