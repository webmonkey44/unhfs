#include <stdio.h>
#include <string.h>

#include "cli.h"
#include "extract.h"
#include "hfs_image.h"
#include "macroman.h"

/*
 * Application lifecycle: parse options, configure shared decoding, verify
 * external tools, dispatch one requested operation, then clean up parser
 * allocations before returning the operation's status.
 */


int
main(
        int argc,
        char **argv)
{
    Options opts;
    int result;

    if (parse_arguments(
            argc,
            argv,
            &opts))
    {
        return 1;
    }

    macroman_set_nonenglish(opts.nonenglish);
    macroman_set_encoding(macenc_by_name(opts.encoding));

    /*
     * --check: read every fork without writing anything.
     */

    if (opts.check)
    {
        if (!opts.image)
        {
            printf("unhfs reads HFS with its built-in libhfs; "
                   "no external tools are needed.\n");
            result = 0;
        }
        else
        {
            result = check_image(&opts);
        }

        cli_cleanup(&opts);
        return result;
    }

    /*
     * --convert
     */

    if (opts.convert)
    {
        result = convert_image(
                opts.image,
                opts.output_image);

        cli_cleanup(&opts);

        return result;
    }

    /*
     * Listing only.
     */

    if (opts.list)
    {
        result = list_image(
                &opts);

        cli_cleanup(&opts);

        return result;
    }

    /*
     * Normal extraction.
     */

    result = extract_image(
            &opts);

    cli_cleanup(&opts);

    return result;
}
/*end of main.c*/