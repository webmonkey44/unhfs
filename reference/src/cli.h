#ifndef CLI_H
#define CLI_H

#include <stdbool.h>
#include <limits.h>

/*
 * Parsed command-line state shared by the application operations.  Image and
 * directory pointers normally refer to argv storage; dynamically allocated
 * output filenames and filter strings are released by cli_cleanup().
 */

typedef struct
{
    const char *image;
    const char *directory;

    bool list;
    bool verbose;
    bool debug;
    bool overwrite;
    bool keep_existing;
    bool check;

    bool convert;
    bool json;
    bool json_file_tree;
    bool nonenglish;
    const char *encoding;       /* --encoding: default script of the names */

    char *output_image;
    char *json_output;
    char *json_file_tree_output;

    char **files;
    int file_count;

} Options;


int parse_arguments(int argc, char **argv, Options *opts);
void cli_cleanup(Options *opts);

/*
 * Global conversion options.
 */


#endif
/*end of cli.h*/