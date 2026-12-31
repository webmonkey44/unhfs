/*
 * macroman.c -- HFS names to Unix path components.
 *
 * Classic Mac OS never converts a name: it draws the bytes in a script.
 * The script is the one in the name's Finder info (fdScript/frScript,
 * bit 7 set), else the system script of the Mac. HFS does not record
 * the system script, so unhfs does what a Mac would do with a guess on
 * top, in the spirit of TECSniffTextEncoding (fewest errors, then most
 * features):
 *
 *  1. Finder info names a script: use it.
 *  2. Pure ASCII: as is.
 *  3. --encoding NAME: use NAME, no guessing (exactly what a Mac with
 *     that system script shows).
 *  4. MacRoman reads cleanly: MacRoman.
 *  5. Otherwise the candidate that reads cleanly with the best score
 *     (see sniff()); ties go to the earlier one in sniff_order.
 *  6. Nothing reads cleanly: MacRoman.
 *
 * The rules are spelled out in docs/NAMES.md; the Rust port must match
 * them exactly.
 */
#include "macroman.h"

#include <stdio.h>
#include <string.h>

#define MAXCP 256

static const MacEncoding *forced;
static const MacEncoding *volume_enc;

void macroman_set_volume_encoding(const MacEncoding *enc)
{
    volume_enc = enc;
}

void macroman_set_encoding(const MacEncoding *enc)
{
    forced = enc;
}

/* Kept for old callers: guessing is always on unless --encoding. */
void macroman_set_nonenglish(bool enabled)
{
    (void)enabled;
}

/* ---- character classes (fixed tables, no locale) ---- */

enum { C_OTHER, C_ASCII_LETTER, C_LATIN, C_CYRILLIC, C_GREEK, C_ARABIC,
       C_HEBREW, C_THAI, C_CJK, C_PUNCT, C_DIGIT_SPACE };

static int is_punct(uint32_t c)
{
    static const uint32_t p[] = {
        0x00A0, 0x00A1, 0x00A2, 0x00A3, 0x00A5, 0x00A7, 0x00A9, 0x00AA,
        0x00AB, 0x00AE, 0x00B0, 0x00B1, 0x00B5, 0x00B6, 0x00B7, 0x00BA,
        0x00BB, 0x00BF, 0x0192, 0x2013, 0x2014, 0x2018, 0x2019, 0x201C,
        0x201D, 0x2020, 0x2022, 0x2026, 0x2030, 0x2039, 0x203A, 0x20AC,
        0x2122, 0x2206, 0xF8FF,
    };
    size_t i;

    for (i = 0; i < sizeof(p) / sizeof(p[0]); i++)
        if (p[i] == c)
            return 1;
    return 0;
}

static int cls(uint32_t c)
{
    if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z'))
        return C_ASCII_LETTER;
    if (c < 0x80)
        return (c >= 0x20 && c != 0x7F) ? C_DIGIT_SPACE : C_OTHER;
    if (is_punct(c))
        return C_PUNCT;
    if ((c >= 0x00C0 && c <= 0x024F && c != 0x00D7 && c != 0x00F7) ||
        (c >= 0x1E00 && c <= 0x1EFF))
        return C_LATIN;
    if (c >= 0x0400 && c <= 0x04FF)
        return C_CYRILLIC;
    if ((c >= 0x0386 && c <= 0x03FF) || (c >= 0x1F00 && c <= 0x1FFF))
        return C_GREEK;
    if ((c >= 0x0600 && c <= 0x06FF) || (c >= 0xFB50 && c <= 0xFDFF) ||
        (c >= 0xFE70 && c <= 0xFEFF))
        return C_ARABIC;
    if ((c >= 0x0590 && c <= 0x05FF) || (c >= 0xFB1D && c <= 0xFB4F))
        return C_HEBREW;
    if (c >= 0x0E00 && c <= 0x0E7F)
        return C_THAI;
    if ((c >= 0x3000 && c <= 0x318F) || (c >= 0x3400 && c <= 0x4DBF) ||
        (c >= 0x4E00 && c <= 0x9FFF) || (c >= 0xAC00 && c <= 0xD7AF) ||
        (c >= 0xF900 && c <= 0xFAFF) || (c >= 0xFF00 && c <= 0xFFEF))
        return C_CJK;
    return C_OTHER;
}

static int is_letter(int k)
{
    return k == C_ASCII_LETTER || k == C_LATIN || k == C_CYRILLIC ||
           k == C_GREEK || k == C_ARABIC || k == C_HEBREW || k == C_THAI ||
           k == C_CJK;
}

/* 1 upper, -1 lower, 0 caseless; Latin, Cyrillic and Greek only. */
static int letter_case(uint32_t c)
{
    if (c >= 'A' && c <= 'Z')
        return 1;
    if (c >= 'a' && c <= 'z')
        return -1;
    if (c >= 0x00C0 && c <= 0x00DE)
        return 1;
    if (c >= 0x00DF && c <= 0x00FF)
        return -1;
    if (c >= 0x0100 && c <= 0x017F) {
        if (c == 0x0130 || c == 0x0178)
            return 1;
        if (c == 0x0131 || c == 0x0138 || c == 0x0149 || c == 0x017F)
            return -1;
        if ((c >= 0x0139 && c <= 0x0148) || (c >= 0x0179 && c <= 0x017E))
            return (c & 1) ? 1 : -1;
        return (c & 1) ? -1 : 1;
    }
    if (c >= 0x0400 && c <= 0x042F)
        return 1;
    if (c >= 0x0430 && c <= 0x045F)
        return -1;
    if (c >= 0x0460 && c <= 0x04FF)
        return (c & 1) ? -1 : 1;
    if (c == 0x0386 || (c >= 0x0388 && c <= 0x03AB))
        return 1;
    if (c >= 0x03AC && c <= 0x03CE)
        return -1;
    return 0;
}

/* Greek and Cyrillic vowels: real words need them. */
static int is_vowel(uint32_t c)
{
    static const char v[] =
        "αεηιουωάέήίόύώϊϋΐΰΑΕΗΙΟΥΩΆΈΉΊΌΎΏ"
        "аеёиоуыэюяАЕЁИОУЫЭЮЯіїєІЇЄ";
    const unsigned char *u = (const unsigned char *)v;

    while (*u) {
        uint32_t d = (uint32_t)(*u & 0x1F) << 6 | (u[1] & 0x3F);
        if (d == c)
            return 1;
        u += 2;
    }
    return 0;
}

/* MacRoman characters that only show up when the bytes are some other
 * encoding read as MacRoman. */
static int roman_bad(uint32_t c)
{
    static const uint32_t b[] = {
        0x00A4, 0x00A8, 0x00AC, 0x00AF, 0x00B4, 0x00B8, 0x0131, 0x02C6,
        0x02C7, 0x02D8, 0x02D9, 0x02DA, 0x02DB, 0x02DC, 0x02DD, 0x03A9,
        0x03C0, 0x2021, 0x201A, 0x201E, 0x2044, 0x2202, 0x220F, 0x2211,
        0x221A, 0x221E, 0x222B, 0x2248, 0x2260, 0x2264, 0x2265, 0x25CA,
        0xFB01, 0xFB02,
    };
    size_t i;

    for (i = 0; i < sizeof(b) / sizeof(b[0]); i++)
        if (b[i] == c)
            return 1;
    return 0;
}

/* ---- decoding helpers ---- */

static int decode_cps(const MacEncoding *e, const unsigned char *in,
                      size_t n, uint32_t *cp, int *ncp, int *units, int *offs)
{
    /* Decodes to code points; units[i] = raw bytes behind cp[i] (0 for
     * the extra code points of a sequence), offs[i] = where they start. */
    char buf[MAXCP * 4];
    const unsigned char *u;
    size_t i = 0;
    int k = 0;

    *ncp = 0;
    while (i < n) {
        size_t len = 1, before;
        unsigned char b = in[i];

        if (b >= 0x80 && (e->lead[(b - 0x80) >> 4] >> (b & 15) & 1))
            len = 2;
        if (i + len > n)
            return -1;
        if (macenc_decode(e, in + i, len, buf, sizeof(buf)) < 0)
            return -1;
        before = (size_t)k;
        for (u = (const unsigned char *)buf; *u; ) {
            uint32_t c;
            if (*u < 0x80) { c = *u++; }
            else if (*u < 0xE0) { c = (uint32_t)(*u & 0x1F) << 6 | (u[1] & 0x3F); u += 2; }
            else if (*u < 0xF0) { c = (uint32_t)(*u & 0x0F) << 12 | (uint32_t)(u[1] & 0x3F) << 6 | (u[2] & 0x3F); u += 3; }
            else { c = (uint32_t)(*u & 0x07) << 18 | (uint32_t)(u[1] & 0x3F) << 12 | (uint32_t)(u[2] & 0x3F) << 6 | (u[3] & 0x3F); u += 4; }
            if (k == MAXCP)
                return -1;
            units[k] = (size_t)k == before ? (int)len : 0;
            offs[k] = (int)i;
            cp[k++] = c;
        }
        i += len;
    }
    *ncp = k;
    return 0;
}

static int utf8_cps(const unsigned char *s, size_t n, uint32_t *cp, int *ncp,
                    int *offs)
{
    size_t i = 0;
    int k = 0;

    while (i < n) {
        uint32_t c = s[i];
        int extra, j;

        if (c < 0x80) extra = 0;
        else if (c >= 0xC2 && c <= 0xDF) { extra = 1; c &= 0x1F; }
        else if (c >= 0xE0 && c <= 0xEF) { extra = 2; c &= 0x0F; }
        else if (c >= 0xF0 && c <= 0xF4) { extra = 3; c &= 0x07; }
        else return -1;
        if (i + (size_t)extra >= n + (extra ? 0 : 1))
            return -1;
        for (j = 1; j <= extra; j++) {
            if ((s[i + j] & 0xC0) != 0x80)
                return -1;
            c = c << 6 | (s[i + j] & 0x3F);
        }
        if ((extra == 2 && (c < 0x800 || (c >= 0xD800 && c <= 0xDFFF))) ||
            (extra == 3 && (c < 0x10000 || c > 0x10FFFF)))
            return -1;
        if (k == MAXCP)
            return -1;
        offs[k] = (int)i;
        cp[k++] = c;
        i += (size_t)extra + 1;
    }
    *ncp = k;
    return 0;
}

/* ---- the sniffer ---- */

enum { F_LATIN, F_UTF8, F_CJK, F_OTHER };

/*
 * Frequent characters: each one in a CJK reading adds 2 to its score.
 * EUC-style encodings overlap (Korean bytes are valid GB2312 and the
 * other way round); real names hit these lists, misreadings rarely do.
 */
static const char freq_korean[] =
    "이다는의에고하을를가지기사리자로서한대수도아나으인정어시해일게라"
    "장전부국상들마제보구적원주소성생우면동니거내진문요회경만위개관공"
    "신와화물실과무미비세오조연각선발결행계명학설업터프램그래파읽저스"
    "트드바러모음집및안용데치폴더템글꼴확판서록운영체네워크새목차번호"
    "도움말사용자설정입력출력저장열기닫기편집보기창";
static const char freq_simp[] =
    "的一是不了在人有我他这个们中来上大为和国地到以说时要就出会可也你"
    "对生能而子那得于着下自之年过发后作里用道行所然家种事成方多经么去"
    "法学如都同现当没动面起看定天分还进好小部其些主样理心本前开但因只"
    "从想实日者意无力它与长把机十民第公此已工使情明性知全三又关点正业"
    "外将两高间由问很最重并物手应向头文体相见被利什二等产或新己制身果"
    "加西月话合回特代内信表化老给世位次度门任常先海通教儿原东声提立及"
    "比员解水名真论处走义各入几口认条平系气题活更别打女变四神总何电数"
    "安少报才结反受目太量再感建务做接必场件计管期市直资命山金指许统区"
    "保至队形社便空决治展马科司五基书非则听白界达光放强即像难且权思王"
    "象完设式色路记南品住告类求据程北边该交规万取格望觉术领共确传师观"
    "清今切院让识候带导争运改收根干造言联持组每车亲极林服快办议往元英"
    "士证近失转夫令准布始怎存未远叫台单影具字爱击流备连调深商算质团集"
    "百需价花华城石级整离况请技际约示复病息究线似官火断精满支视消越器"
    "容照须九增研写称企八功包片史委查轻易早曾除农找装广显图念六引历首"
    "医局突专费号尽另周较注语仅考落青随选列红响虽推势参希古众构房半节"
    "读阅档案软件版本说明帮助安装卸载驱动程序系统文件夹资料工具字体网络"
    "打印扩展控制面板窗口编辑删除复制粘贴保存退出";
static const char freq_trad[] =
    "的一是不了在人有我他這個們中來上大為和國地到以說時要就出會可也你"
    "對生能而子那得於著下自之年過發後作裡用道行所然家種事成方多經麼去"
    "法學如都同現當沒動面起看定天分還進好小部其些主樣理心本前開但因只"
    "從想實日者意無力它與長把機十民第公此已工使情明性知全三又關點正業"
    "外將兩高間由問很最重並物手應向頭文體相見被利什二等產或新己製身果"
    "加西月話合回特代內信表化老給世位次度門任常先海通教兒原東聲提立及"
    "比員解水名真論處走義各入幾口認條平系氣題活更別打女變四神總何電數"
    "安少報才結反受目太量再感建務做接必場件計管期市直資命山金指許統區"
    "保至隊形社便空決治展馬科司五基書非則聽白界達光放強即像難且權思王"
    "象完設式色路記南品住告類求據程北邊該交規萬取格望覺術領共確傳師觀"
    "清今切院讓識候帶導爭運改收根乾造言聯持組每車親極林服快辦議往元英"
    "士證近失轉夫令準布始怎存未遠叫台單影具字愛擊流備連調深商算質團集"
    "百需價花華城石級整離況請技際約示複病息究線似官火斷精滿支視消越器"
    "容照須九增研寫稱企八功包片史委查輕易早曾除農找裝廣顯圖念六引歷首"
    "醫局突專費號盡另週較注語僅考落青隨選列紅響雖推勢參希古眾構房半節"
    "讀閱檔案軟體版本說明幫助安裝移除驅動程式系統檔案夾資料工具字型網路"
    "列印延伸控制台視窗編輯刪除拷貝貼上儲存結束";

static int in_utf8_list(const char *list, uint32_t c)
{
    const unsigned char *u = (const unsigned char *)list;

    while (*u) {
        uint32_t d;
        if (*u < 0x80) { d = *u++; }
        else if (*u < 0xE0) { d = (uint32_t)(*u & 0x1F) << 6 | (u[1] & 0x3F); u += 2; }
        else { d = (uint32_t)(*u & 0x0F) << 12 | (uint32_t)(u[1] & 0x3F) << 6 | (u[2] & 0x3F); u += 3; }
        if (d == c)
            return 1;
    }
    return 0;
}

typedef struct {
    const char *id;     /* macenc id, or "utf8" */
    int family;
    int letter;         /* letter class that scores (F_OTHER) */
    uint16_t common[4][2]; /* common double-byte ranges (F_CJK) */
    const char *freq;   /* frequent characters (F_CJK), or NULL */
} Cand;

static const Cand sniff_order[] = {
    {"centeuro", F_LATIN, C_LATIN, {{0}}},
    {"turkish", F_LATIN, C_LATIN, {{0}}},
    {"icelandic", F_LATIN, C_LATIN, {{0}}},
    {"croatian", F_LATIN, C_LATIN, {{0}}},
    {"romanian", F_LATIN, C_LATIN, {{0}}},
    {"utf8", F_UTF8, 0, {{0}}},
    {"japanese", F_CJK, C_CJK, {{0x829F, 0x82F1}, {0x8340, 0x8396},
                                {0x889F, 0x9872}, {0x8140, 0x81AC}}, NULL},
    {"chinesetrad", F_CJK, C_CJK, {{0xA440, 0xC67E}, {0xA140, 0xA3BF}}, freq_trad},
    {"chinesesimp", F_CJK, C_CJK, {{0xB0A1, 0xD7FE}, {0xA1A1, 0xA3FE}}, freq_simp},
    {"korean", F_CJK, C_CJK, {{0xB0A1, 0xC8FE}, {0xA1A1, 0xA3FE}}, freq_korean},
    /* Scripts whose letters never use bytes 0x80-0x9F come before
     * Cyrillic (uppercase lives there): on a tie, an all-lowercase
     * reading is the likelier mistake. */
    {"arabic", F_OTHER, C_ARABIC, {{0}}},
    {"farsi", F_OTHER, C_ARABIC, {{0}}},
    {"hebrew", F_OTHER, C_HEBREW, {{0}}},
    {"thai", F_OTHER, C_THAI, {{0}}},
    {"greek", F_OTHER, C_GREEK, {{0}}},
    {"cyrillic", F_OTHER, C_CYRILLIC, {{0}}},
};

/*
 * Returns -1 if the reading is not clean, else its score.
 *
 * Not clean: a character outside ASCII, the family's letters and the
 * shared punctuation list; for MacRoman one of roman_bad(); a word
 * (run of letters) that mixes ASCII letters with Cyrillic, Greek,
 * Arabic, Hebrew or Thai letters; a non-ASCII uppercase letter right
 * after a lowercase one; punctuation other than ’ ‘ · between letters.
 */
static int judge(const uint32_t *cp, const int *units, const int *offs,
                 int n, const unsigned char *raw, const Cand *c, int roman)
{
    int i, score = 0;

    for (i = 0; i < n; i++) {
        int k = cls(cp[i]);
        int prev = i > 0 ? cls(cp[i - 1]) : C_OTHER;
        int next = i + 1 < n ? cls(cp[i + 1]) : C_OTHER;

        if (k == C_OTHER)
            return -1;
        if (cp[i] >= 0x80) {
            if (roman) {
                if (roman_bad(cp[i]) || (k != C_LATIN && k != C_PUNCT))
                    return -1;
            } else if (c->family == F_UTF8) {
                if (k == C_OTHER)
                    return -1;
            } else if (k != C_PUNCT && k != c->letter) {
                return -1;
            }
        }
        if (k == C_PUNCT && is_letter(prev) && is_letter(next) &&
            cp[i] != 0x2019 && cp[i] != 0x2018 && cp[i] != 0x00B7 &&
            cp[i] != 0x00A0)
            return -1;
        if (cp[i] >= 0x80 && letter_case(cp[i]) == 1 && i > 0 &&
            letter_case(cp[i - 1]) == -1)
            return -1;
        if ((k == C_CYRILLIC || k == C_GREEK || k == C_ARABIC ||
             k == C_HEBREW || k == C_THAI) &&
            (prev == C_ASCII_LETTER || next == C_ASCII_LETTER))
            return -1;

        /* Names carry no Hebrew points, Arabic harakat or tatweel. */
        if ((cp[i] >= 0x0591 && cp[i] <= 0x05C7) ||
            (cp[i] >= 0x064B && cp[i] <= 0x065F) || cp[i] == 0x0640)
            return -1;

        /* Greek final sigma only ends a word. */
        if (cp[i] == 0x03C2 && is_letter(next))
            return -1;

        /* A Greek or Cyrillic word of 3+ letters needs a vowel. */
        if ((k == C_GREEK || k == C_CYRILLIC) &&
            (i == 0 || cls(cp[i - 1]) != k)) {
            int j = i, vowels = 0;
            while (j < n && cls(cp[j]) == k)
                vowels += is_vowel(cp[j++]);
            if (j - i >= 3 && vowels == 0)
                return -1;
        }

        /* A double-byte character whose second byte is an ASCII letter,
         * wedged between ASCII letters: a Latin word misread. */
        if (units[i] == 2 && i > 0 && i + 1 < n &&
            prev == C_ASCII_LETTER && next == C_ASCII_LETTER &&
            ((raw[offs[i] + 1] >= 'A' && raw[offs[i] + 1] <= 'Z') ||
             (raw[offs[i] + 1] >= 'a' && raw[offs[i] + 1] <= 'z')))
            return -1;

        /* score */
        if (cp[i] >= 0x80 && !roman) {
            if (c->family == F_UTF8) {
                score += 2;
            } else if (c->family == F_CJK) {
                if (units[i] == 2) {
                    unsigned v = (unsigned)raw[offs[i]] << 8 | raw[offs[i] + 1];
                    int j, common = 0;
                    for (j = 0; j < 4 && c->common[j][0]; j++)
                        if (v >= c->common[j][0] && v <= c->common[j][1])
                            common = 1;
                    score += common ? 2 : 1;
                    if (c->freq && in_utf8_list(c->freq, cp[i]))
                        score += 2;
                }
            } else if (k == c->letter) {
                score += 1;
            }
        }
    }
    return score;
}

static const char *sniff(const unsigned char *raw, size_t n)
{
    uint32_t cp[MAXCP];
    int units[MAXCP], offs[MAXCP], ncp, best = 0, s;
    const char *pick = "roman";
    size_t i;

    /* The volume's script first, as the system script would be. */
    if (volume_enc) {
        for (i = 0; i < sizeof(sniff_order) / sizeof(sniff_order[0]); i++)
            if (strcmp(sniff_order[i].id, volume_enc->id) == 0 &&
                decode_cps(volume_enc, raw, n, cp, &ncp, units, offs) == 0 &&
                judge(cp, units, offs, ncp, raw, &sniff_order[i], 0) > 0)
                return volume_enc->id;
    }

    if (decode_cps(macenc_by_script(0), raw, n, cp, &ncp, units, offs) == 0 &&
        judge(cp, units, offs, ncp, raw, NULL, 1) >= 0)
        return "roman";

    for (i = 0; i < sizeof(sniff_order) / sizeof(sniff_order[0]); i++) {
        const Cand *c = &sniff_order[i];

        if (c->family == F_UTF8) {
            int j;
            if (utf8_cps(raw, n, cp, &ncp, offs) != 0)
                continue;
            for (j = 0; j < ncp; j++)
                units[j] = 1;
        } else if (decode_cps(macenc_by_name(c->id), raw, n, cp, &ncp,
                              units, offs) != 0) {
            continue;
        }
        s = judge(cp, units, offs, ncp, raw, c, 0);
        if (s > best) {
            best = s;
            pick = c->id;
        }
    }
    return pick;
}

/* ---- public ---- */

void json_escape_to(FILE *fp, const char *text)
{
    const unsigned char *p = (const unsigned char *)text;

    for (; p && *p; p++) {
        if (*p == '"')
            fputs("\\\"", fp);
        else if (*p == '\\')
            fputs("\\\\", fp);
        else if (*p == '\n')
            fputs("\\n", fp);
        else if (*p == '\r')
            fputs("\\r", fp);
        else if (*p == '\t')
            fputs("\\t", fp);
        else if (*p < 0x20 || *p == 0x7F)
            fprintf(fp, "\\u%04x", *p);
        else
            fputc(*p, fp);
    }
}

void hex_name(const char *input, char *out, size_t size)
{
    static const char hx[] = "0123456789abcdef";
    const unsigned char *p = (const unsigned char *)input;
    size_t o = 0;

    for (; *p && o + 3 <= size; p++) {
        out[o++] = hx[*p >> 4];
        out[o++] = hx[*p & 15];
    }
    out[o < size ? o : size - 1] = '\0';
}

static int unix_component(char *out, size_t size)
{
    /* '/' is the Unix separator: show it as U+2215 DIVISION SLASH. */
    char tmp[PATH_MAX];
    size_t i, o = 0, n = strlen(out);

    if (n == 0 || strcmp(out, ".") == 0 || strcmp(out, "..") == 0) {
        if (size < 3)
            return -1;
        strcpy(out, "__");
        return 0;
    }
    for (i = 0; i < n; i++) {
        if (out[i] == '/') {
            if (o + 3 >= sizeof(tmp))
                return -1;
            tmp[o++] = (char)0xE2;
            tmp[o++] = (char)0x88;
            tmp[o++] = (char)0x95;
        } else {
            if (o + 1 >= sizeof(tmp))
                return -1;
            tmp[o++] = out[i];
        }
    }
    if (o + 1 > size)
        return -1;
    memcpy(out, tmp, o);
    out[o] = '\0';
    return 0;
}

int macroman_decode_raw(const char *input, unsigned char script,
                        char *output, size_t output_size,
                        const char **encoding)
{
    const unsigned char *raw = (const unsigned char *)input;
    size_t n = strlen(input), i;
    const MacEncoding *e = NULL;
    const char *id = NULL;
    int ascii = 1;

    for (i = 0; i < n; i++)
        if (raw[i] >= 0x80)
            ascii = 0;

    if (script & 0x80)                          /* 1. Finder info */
        e = macenc_by_script(script & 0x7F);
    if (e && macenc_decode(e, raw, n, output, output_size) == 0) {
        id = e->id;
        goto done;
    } else if (ascii) {                         /* 2. ASCII */
        id = "roman";
    } else if (forced) {                        /* 3. --encoding */
        id = macenc_decode(forced, raw, n, output, output_size) == 0 ?
             forced->id : "roman";
        if (strcmp(id, forced->id) == 0)
            goto done;
    } else {                                    /* 4.-6. guess */
        id = sniff(raw, n);
    }

    if (strcmp(id, "utf8") == 0) {
        if (n + 1 > output_size)
            return -1;
        memcpy(output, input, n + 1);
    } else if (macenc_decode(macenc_by_name(id), raw, n, output,
                             output_size) != 0) {
        return -1;
    }
done:
    if (encoding)
        *encoding = id;
    return 0;
}

int macroman_decode_name_ex(const char *input, unsigned char script,
                            char *output, size_t output_size,
                            const char **encoding)
{
    if (macroman_decode_raw(input, script, output, output_size, encoding))
        return -1;
    return unix_component(output, output_size);
}

int macroman_decode_name(const char *input, unsigned char script,
                         char *output, size_t output_size)
{
    return macroman_decode_name_ex(input, script, output, output_size, NULL);
}
