#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "cli.h"
#include "macenc.h"

/*
 * Command-line ownership boundary.  This parser validates option arguments,
 * records positional image/filter values, allocates persistent output names,
 * and derives default filenames only after the input image is known.
 */

/*
 * Global conversion options.
 */


static void
free_options(
        Options *opts)
{
    /* Release only heap-owned fields; argv-backed pointers are never freed. */
    if (!opts)
        return;

    if (opts->files)
    {
        for (int i = 0; i < opts->file_count; i++)
        {
            free(opts->files[i]);
        }

        free(opts->files);

        opts->files = NULL;
        opts->file_count = 0;
    }

    if (opts->output_image)
    {
        free(opts->output_image);
        opts->output_image = NULL;
    }

    if (opts->json_output)
    {
        free(opts->json_output);
        opts->json_output = NULL;
    }

    if (opts->json_file_tree_output)
    {
        free(opts->json_file_tree_output);
        opts->json_file_tree_output = NULL;
    }

    opts->convert = false;
    opts->json = false;
    opts->json_file_tree = false;
    opts->nonenglish = false;
    opts->encoding = NULL;

    opts->image = NULL;
    opts->directory = NULL;

    opts->list = false;
    opts->verbose = false;
    opts->debug = false;
    opts->overwrite = false;
    opts->keep_existing = false;
    opts->check = false;
}





int
parse_arguments(
        int argc,
        char **argv,
        Options *opts)
{
    /* Parse left-to-right so repeated options have predictable last-value
     * behavior and positional arguments remain image followed by filters. */
    memset(opts, 0, sizeof(*opts));

    opts->directory = NULL;
    opts->json_file_tree = false;
    opts->json_file_tree_output = NULL;

    for (int i = 1; i < argc; i++)
    {
        if (argv[i][0] == '-')
        {
            if (strcmp(argv[i], "-t") == 0)
            {
                opts->list = true;
            }
            else if (strcmp(argv[i], "-v") == 0)
            {
                opts->verbose = true;
            }
            else if (strcmp(argv[i], "-o") == 0)
            {
                opts->overwrite = true;
            }
            else if (strcmp(argv[i], "-k") == 0)
            {
                opts->keep_existing = true;
            }
            else if (strcmp(argv[i], "-c") == 0 ||
                     strcmp(argv[i], "--check") == 0)
            {
                opts->check = true;
            }
            else if (strcmp(argv[i], "-C") == 0)
            {
                if (++i >= argc)
                {
                    fprintf(stderr,
                            "-C requires a directory\n");

                    free_options(opts);
                    return 1;
                }

                opts->directory = argv[i];
            }
            else if (strcmp(argv[i], "-z") == 0 ||
                     strcmp(argv[i], "--gzip") == 0 ||
                     strcmp(argv[i], "-J") == 0 ||
                     strcmp(argv[i], "--xz") == 0 ||
                     strcmp(argv[i], "--zip") == 0 ||
                     strcmp(argv[i], "--7z") == 0 ||
                     strcmp(argv[i], "--member") == 0 ||
                     strcmp(argv[i], "-I") == 0 ||
                     strncmp(argv[i], "--use-compress-program", 22) == 0)
            {
                fprintf(stderr,
                        "%s: compressed images are read by the Rust unhfs only\n",
                        argv[i]);
                free_options(opts);
                return 1;
            }
            else if (strcmp(argv[i], "--convert") == 0)
            {
                opts->convert = true;
            }
            else if (strcmp(argv[i], "--debug") == 0)
            {
                opts->debug = true;
            }
            else if (strcmp(argv[i], "--nonenglish") == 0)
            {
                opts->nonenglish = true;
            }
            else if (strncmp(argv[i], "--encoding=", 11) == 0 ||
                     strcmp(argv[i], "--encoding") == 0)
            {
                const char *e = argv[i][10] == '=' ? argv[i] + 11 :
                                (i + 1 < argc ? argv[++i] : NULL);
                if (!e || !macenc_by_name(e))
                {
                    int k;
                    fprintf(stderr, "Unknown encoding: %s\nKnown:", e ? e : "");
                    for (k = 0; k < macenc_count; k++)
                        fprintf(stderr, " %s", macenc_list[k].id);
                    fprintf(stderr, "\n");
                    return 1;
                }
                opts->encoding = e;
            }
            else if (strncmp(argv[i], "--json=", 7) == 0)
            {
                const char *filename = argv[i] + 7;

                opts->json = true;

                if (*filename == '\0')
                {
                    fprintf(stderr,
                            "--json requires a filename\n");

                    free_options(opts);
                    return 1;
                }

                opts->json_output = strdup(filename);

                if (!opts->json_output)
                {
                    fprintf(stderr,
                            "Out of memory.\n");

                    free_options(opts);
                    return 1;
                }
            }
            else if (strcmp(argv[i], "--json") == 0)
            {
                opts->json = true;
                opts->json_output = NULL;
            }
            else if (strncmp(argv[i], "--json-file-tree=", 17) == 0)
            {
                const char *filename = argv[i] + 17;

                opts->json_file_tree = true;

                if (*filename == '\0')
                {
                    fprintf(stderr,
                            "--json-file-tree requires a filename\n");

                    free_options(opts);
                    return 1;
                }

                opts->json_file_tree_output = strdup(filename);

                if (!opts->json_file_tree_output)
                {
                    fprintf(stderr,
                            "Out of memory.\n");

                    free_options(opts);
                    return 1;
                }
            }
            else if (strcmp(argv[i], "--json-file-tree") == 0)
            {
                opts->json_file_tree = true;
                opts->json_file_tree_output = NULL;
            }
            else if (strncmp(argv[i], "--tjson=", 8) == 0)
            {
                const char *filename = argv[i] + 8;

                opts->json_file_tree = true;

                if (*filename == '\0')
                {
                    fprintf(stderr,
                            "--tjson requires a filename\n");

                    free_options(opts);
                    return 1;
                }

                opts->json_file_tree_output = strdup(filename);

                if (!opts->json_file_tree_output)
                {
                    fprintf(stderr,
                            "Out of memory.\n");

                    free_options(opts);
                    return 1;
                }
            }
            else if (strcmp(argv[i], "--tjson") == 0)
            {
                opts->json_file_tree = true;
                opts->json_file_tree_output = NULL;
            }
            else if (strcmp(argv[i], "-O") == 0 ||
                     strcmp(argv[i], "--output") == 0)
            {
                if (++i >= argc)
                {
                    fprintf(stderr,
                            "--output requires a filename\n");

                    free_options(opts);
                    return 1;
                }

                opts->output_image = strdup(argv[i]);

                if (!opts->output_image)
                {
                    fprintf(stderr,
                            "Out of memory.\n");

                    free_options(opts);
                    return 1;
                }
            }
            else
            {
                fprintf(stderr,
                        "Unknown option: %s\n",
                        argv[i]);

                free_options(opts);
                return 1;
            }
        }
        else if (!opts->image)
        {
            opts->image = argv[i];
        }
        else
        {
            char **new_files =
                realloc(opts->files,
                        (opts->file_count + 1) *
                        sizeof(char *));

            if (!new_files)
            {
                fprintf(stderr,
                        "Memory allocation failed\n");

                free_options(opts);
                return 1;
            }

            opts->files = new_files;

            opts->files[opts->file_count] =
                strdup(argv[i]);

            if (!opts->files[opts->file_count])
            {
                fprintf(stderr,
                        "Memory allocation failed\n");

                free_options(opts);
                return 1;
            }

            opts->file_count++;
        }
    }

    if (opts->check)
        return 0;

    if (!opts->image)
    {
        fprintf(stderr,
            "Usage: unhfs [options] image\n"
            "\n"
            "Options:\n"
            "  -t               List contents only\n"
            "  -v               Verbose output\n"
            "  -o               Overwrite existing files\n"
            "  -k               Keep existing files\n"
            "  -C DIR           Extract into DIR\n"
            "  -c,--check       Read every fork of the image, write nothing\n"
            "  --convert        Convert image only\n"
            "  --debug          Enable debug output\n"
            "  --encoding NAME  Read names that carry no script in their Finder\n"
            "                   info as NAME, as a Mac with that system script\n"
            "                   shows them (roman, centeuro, icelandic, turkish,\n"
            "                   croatian, romanian, japanese, chinesetrad,\n"
            "                   chinesesimp, korean, cyrillic, greek, arabic,\n"
            "                   hebrew, farsi, thai). Default: guess per name.\n"
            "  --json[=FILE]    Write JSON extraction manifest\n"
            "                   (default: IMAGE.json)\n"
            "  --json-file-tree[=FILE]  Write JSON filesystem tree manifest\n"
            "                           (default: IMAGE-file-tree.json)\n"
            "  --tjson[=FILE]  Alias for --json-file-tree\n"
            "                  (default: IMAGE-file-tree.json)\n"
            "  -O FILE          Output converted image\n"
            "  --output FILE    Output converted image\n"
            "  -z, --gzip       Image is gzip-compressed (found by itself too)\n"
            "  -J, --xz         Image is xz-compressed (found by itself too)\n"
            "  --zip, --7z      Image is in a zip or 7z archive\n"
            "  --member NAME    Archive member to read (default: the only\n"
            "                   file, else the first disk image)\n"
            "  -I PROG          Decompress with PROG -d\n"
            "  --use-compress-program=PROG  Same as -I PROG\n"
            "  (compressed images: Rust unhfs only)\n");

        free_options(opts);
        return 1;
    }

    if (opts->convert &&
        opts->output_image == NULL)
    {
        const char *dot = strrchr(opts->image, '.');

        if (dot)
        {
            size_t len = dot - opts->image;

            opts->output_image = malloc(len + 5);

            if (!opts->output_image)
            {
                free_options(opts);
                return 1;
            }

            memcpy(opts->output_image,
                   opts->image,
                   len);

            strcpy(opts->output_image + len,
                   ".hfs");
        }
        else
        {
            opts->output_image =
                malloc(strlen(opts->image) + 5);

            if (!opts->output_image)
            {
                free_options(opts);
                return 1;
            }

            sprintf(opts->output_image,
                    "%s.hfs",
                    opts->image);
        }
    }

    if (opts->json &&
        opts->json_output == NULL)
    {
        const char *dot = strrchr(opts->image, '.');

        if (dot)
        {
            size_t len = dot - opts->image;

            opts->json_output = malloc(len + 6);

            if (!opts->json_output)
            {
                free_options(opts);
                return 1;
            }

            memcpy(opts->json_output,
                   opts->image,
                   len);

            strcpy(opts->json_output + len,
                   ".json");
        }
        else
        {
            opts->json_output =
                malloc(strlen(opts->image) + 6);

            if (!opts->json_output)
            {
                free_options(opts);
                return 1;
            }

            sprintf(opts->json_output,
                    "%s.json",
                    opts->image);
        }
    }

    if (opts->json_file_tree &&
        opts->json_file_tree_output == NULL)
    {
        const char *dot = strrchr(opts->image, '.');

        if (dot)
        {
            size_t len = dot - opts->image;

            opts->json_file_tree_output = malloc(len + 17);

            if (!opts->json_file_tree_output)
            {
                free_options(opts);
                return 1;
            }

            memcpy(opts->json_file_tree_output,
                   opts->image,
                   len);

            strcpy(opts->json_file_tree_output + len,
                   "-file-tree.json");
        }
        else
        {
            opts->json_file_tree_output =
                malloc(strlen(opts->image) + 17);

            if (!opts->json_file_tree_output)
            {
                free_options(opts);
                return 1;
            }

            sprintf(opts->json_file_tree_output,
                    "%s-file-tree.json",
                    opts->image);
        }
    }

    return 0;
}






void
cli_cleanup(
        Options *opts)
{
    free_options(opts);
}
/*end of cli.c*/