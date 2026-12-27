// The engine behind the Mac app. See crates/engine/src/lib.rs.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct LbJob LbJob;
typedef struct LbStop LbStop;
typedef struct LbBurn LbBurn;

typedef struct {
    double speed;       // mm/s
    double power;       // percent
    double khz;
    double pitch;       // mm between lines
    double turn;        // degrees between passes
    uint16_t ns;
    uint16_t passes;
} LbRecipe;

typedef struct {
    LbRecipe solid;     // for shapes, and for even greys, which become spaced lines
    LbRecipe photo;     // for photos and fades, which become dots
    uint8_t style;      // 0 lets each part of the art decide, 1 draws it all as shapes, 2 as dots
    bool mark_dark;     // engrave the dark parts instead of the light ones
    bool silver;        // a silver card, which solid and photo darken: one pass, on lines as fine as the mirrors can place
} LbSetup;

// A box in mm from the top left of the card.
typedef struct {
    double x, y, w, h;
    bool gap;           // a gap that may close up, not a line that may break
} LbSpot;

// One piece of text over the art, as outlines in mm, right and down from the middle of the card.
typedef struct {
    const uint8_t *verbs;           // 0 move, 1 line, 2 curve with 2 points, 3 curve with 3, 4 close with none
    size_t verb_count;
    const double *points;           // right and down in turn, two numbers a point
    size_t point_count;
    double corners[8];              // of its box, in order
    uint8_t clear;                  // 0 lets the art decide, 1 none, 2 outline, 3 box
    double clear_mm;
    double thicker;                 // added to the width of every stroke, mm
} LbText;

typedef struct {
    bool over_photo;                // it lies over a photo or a fade
    bool lost;                      // it lies on art that is engraved too, with no clear space
    bool thin, tight;               // strokes, or gaps, too narrow to engrave cleanly
    double add;                     // what to add to thicker to make every stroke wide enough, mm
} LbTextFacts;

typedef struct {
    LbRecipe recipe;
    LbSpot area;
    char name[4];       // such as "C3"
} LbCell;

typedef struct {
    uint16_t ns;
    double full_khz;    // lowest rate that gives full power
    double max_khz;
} LbPulse;

typedef struct {
    double seconds;                 // estimate
    double page_w, page_h;          // the artwork's own size, mm
    double width, height;           // the card as planned, mm
    double fitted_w, fitted_h;      // the artwork on the card, mm
    size_t lines;
    const LbSpot *spots;            // detail too fine to engrave cleanly, owned by the job
    size_t spot_count;
    double edge;                    // from the outermost mark to the edge, mm; under 0 is past a round corner, 0 runs off a side
    bool linked;                    // a picture in it is linked, not embedded, so it is missing
    bool cropped;                   // the page around a card was left out
    bool solid;                     // which recipes the job uses
    bool photo;
    double strength;                // how much dye a filled area should lose, 0 to 1. An estimate
} LbInfo;

// Functions that can fail return NULL or false and set *error, to free with lb_free_text.
void lb_free_text(char *text);

// Plan artwork on a card, turned to suit it. Never touches the laser.
LbJob *lb_plan(const uint8_t *svg, size_t len, const LbSetup *setup, char **error);
// The same with text over the art. Text is always filled with the solid settings and always engraved,
// whatever the style and mark_dark. lb_text_facts is false past the last text.
LbJob *lb_plan_text(const uint8_t *svg, size_t len, const LbSetup *setup, const LbText *texts, size_t count, char **error);
bool lb_text_facts(const LbJob *job, size_t i, LbTextFacts *out);
// The card some artwork goes on, mm. False if the artwork can't be read.
bool lb_card_size(const uint8_t *svg, size_t len, double *width, double *height);
// The size of an upright card, mm.
void lb_card(double *width, double *height);
// The radius of the corners of an object this big, mm. 0 if they are square.
double lb_corner(double width, double height);
// The SVG with some more SVG drawn over it, in mm right and down from the middle of the card.
// Free it with lb_free_text.
char *lb_svg_with(const uint8_t *svg, size_t len, const uint8_t *group, size_t group_len, char **error);
// The card of test squares, and square i of it. lb_test_cell and lb_pulse are false past the last.
LbJob *lb_test_card(char **error);
bool lb_test_cell(size_t i, LbCell *out);
// The same for silver cards, which are marked dark.
LbJob *lb_silver_card(char **error);
bool lb_silver_cell(size_t i, LbCell *out);
bool lb_pulse(size_t i, LbPulse *out);
LbInfo lb_info(const LbJob *job);
void lb_free_job(LbJob *job);

// A picture of part of the card during the job: width x height pixels of px mm, from (left, top) mm
// from the card's top left. NULL if that makes no sense. It may outlive the job.
LbBurn *lb_burn_new(const LbJob *job, double left, double top, size_t width, size_t height, double px);
// The card as it looks after some seconds, in the colours of the card and of its marks, as 4 bytes a pixel: red, green, blue, 255. Quickest going
// forward. One thread at a time.
bool lb_burn_draw(LbBurn *burn, double seconds, const uint8_t card[3], const uint8_t mark[3], uint8_t *out);
void lb_burn_free(LbBurn *burn);
// Where the laser is after some seconds, in mm from the card's top left.
bool lb_burn_at(const LbJob *job, double seconds, double *x, double *y);

LbStop *lb_stop_new(void);
void lb_stop(LbStop *stop);         // from any thread
void lb_stop_free(LbStop *stop);

// True if one laser is plugged in. Sends nothing to it.
bool lb_connected(void);

// Trace the card outline with the red light until stopped or time is up. Blocks. The engraving
// beam stays off. lens is the path of a .cor file, which must load.
bool lb_red_card(double width, double height, double seconds, const char *lens, const LbStop *stop, char **error);

// The same around the shapes the job would engrave, dark between them. lb_outline gives corner i of
// each closed shape in mm from the card's top left. It is false past the last corner, which is the
// first one again, and past the last shape.
bool lb_red_art(const LbJob *job, double seconds, const char *lens, const LbStop *stop, char **error);
bool lb_outline(const LbJob *job, size_t shape, size_t i, double *x, double *y);

// FIRES THE ENGRAVING LASER. Call only from a deliberate act by the person at the machine. Blocks.
// progress gets seconds done and seconds expected, on the calling thread.
bool lb_engrave(const LbJob *job, const char *lens, const LbStop *stop,
                void (*progress)(double done, double total, void *context), void *context, char **error);
