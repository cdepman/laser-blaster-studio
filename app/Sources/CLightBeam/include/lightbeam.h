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

// Cartridge cases, only to look at for now. LbCasing is not an LbJob, so nothing that moves the laser takes one.
// Places are mm from the head and turns from the seam. The page is flat: from the head on the left to the mouth, and one turn down.
typedef struct LbCasing LbCasing;

typedef struct {
    double size;        // of one repeat: 1 touches the next one
    double along;       // mm toward the mouth, on the page
    double around;      // turns
    uint32_t repeats;   // around the case
    bool whole;         // body, shoulder and neck, or only the body
    bool dark;          // the pattern is the dark parts of the art
    bool away;          // cut everything but the pattern
    bool fill;          // repeat it along the case too, over the whole area
} LbLayout;

typedef struct {
    double page_w, page_h;  // mm
    double z0, z1;          // the engraved area
    double body, neck;      // where the body ends and the neck begins
    double tile_w, tile_h;  // one repeat on the page
    double share;           // of the area that is cut, 0 to 1
    double fine_from;       // the first place with something too fine, or -1
    size_t spot_count;
    bool cut;               // some art is past the ends of the area
    bool meets;             // the art meets itself at the seam
} LbCasingInfo;

// The layout to begin with for some art.
bool lb_casing_start(const uint8_t *svg, size_t len, LbLayout *out, char **error);
// NULL and an error if the art can't go on a case.
LbCasing *lb_casing_new(const uint8_t *svg, size_t len, const LbLayout *layout, char **error);
void lb_casing_free(LbCasing *c);
LbCasingInfo lb_casing_info(const LbCasing *c);
// Details that are too fine, on the page.
bool lb_casing_spot(const LbCasing *c, size_t i, LbSpot *out);
// From a place on the page, 0 to 1 each way, to the case, and back for the way along it.
bool lb_casing_at(const LbCasing *c, double x, double y, double *z, double *turn);
double lb_casing_page(const LbCasing *c, double z);
// Where a part of the way along the metal is, 0 to 1.
double lb_casing_skin_z(const LbCasing *c, double f);
bool lb_casing_marked(const LbCasing *c, double z, double turn);
// How much of each pixel is cut, one byte each: over the page, or over the metal's own skin, which a solid model needs.
bool lb_casing_draw(const LbCasing *c, bool skin, size_t w, size_t h, uint8_t *out);
// A normal map for a skin, 4 bytes a pixel. How deep it looks is only an illustration.
bool lb_casing_relief(const uint8_t *skin, size_t w, size_t h, float strength, uint8_t *out);
// The outline of the case, head to mouth. False past the end.
bool lb_casing_point(size_t i, double *z, double *r);
double lb_casing_radius(double z);
// A blank page at true size with the parts of the case drawn on it. Free with lb_free_text.
char *lb_casing_template(bool whole, char **error);

// A casing job on the rotary, to watch before there is one. An LbRun is not an LbJob either.
typedef struct LbRun LbRun;

// Measured on the machine. 0 is not measured yet, and then the plan assumes something.
typedef struct {
    double pivot;           // mm from best focus up to where the beam seems to swing from
    double base, shoulder, neck, length; // the case, mm
    uint32_t steps;         // of the rotary, per turn
    uint32_t looped_steps, looped_turns; // a line came back onto itself with these
    int32_t way;            // 1 turns like the plan, -1 the other way
} LbRotary;

typedef struct {
    double seconds, burning, turning;
    size_t stage_count;     // lens heights
    size_t stop_count;      // waits for a person
    double stop;            // seconds one may take: a guess, and not in the others
    uint32_t passes, turns;
    uint32_t missing;       // not measured: 1 steps, 2 the line coming back, 4 the way it turns, 8 pivot, 16 size
} LbRunInfo;

typedef struct {
    double z0, z1;          // mm from the head
    double lower;           // how far the lens goes down before it
    double start, end;      // seconds
    double skin0, skin1;    // along the skin, 0 to 1
    uint32_t strips;        // in a turn
} LbStage;

typedef struct {
    double at;              // seconds
    double lower;           // the lens, mm. 0 is a stop to clean the case
    uint32_t zone;
} LbHalt;

typedef struct {
    double part;            // of the strip, 0 to 1
    double turned;          // turns since the start
    double first;           // where strip 0 begins on this pass, in turns from the seam
    uint32_t zone, pass, strip;
    bool is_turning;
} LbMoment;

// Stops to clean the case after each `clean` passes, if more follow there. 0 never does.
LbRun *lb_run_new(const uint8_t *svg, size_t len, const LbLayout *layout, const LbRotary *setup, uint32_t passes, uint32_t clean, char **error);
void lb_run_free(LbRun *r);
LbRunInfo lb_run_info(const LbRun *r);
bool lb_run_stage(const LbRun *r, size_t i, LbStage *out);
bool lb_run_halt(const LbRun *r, size_t i, LbHalt *out);
bool lb_run_at(const LbRun *r, double seconds, LbMoment *out);
// How many passes a place has had by then.
uint32_t lb_run_passes(const LbRun *r, const LbMoment *m, double z, double turn);

// Measuring the rotary, with the red light and the laser disabled. The window talks to an LbDesk from any thread while
// lb_desk_run blocks another.
typedef struct LbDesk LbDesk;

typedef struct {
    uint32_t kind;          // 0 ready, 1 on the way, 2 a turn is over, 3 no answer: warn now, the rest takes seconds
    uint32_t at;            // steps from where it began
    double seconds;
    bool was_seen;          // the board said that it was moving
    uint16_t reading[4];    // its own answer about the position
} LbDeskEvent;

// Steps of a first move, and the position past which a second kind of first move is needed.
extern const uint32_t LB_DESK_FIRST, LB_DESK_PROVEN;

LbDesk *lb_desk_new(void);
void lb_desk_free(LbDesk *d);
// Ends everything at once.
void lb_desk_stop(const LbDesk *d);
// The button is down. Letting go ends a turn after the short move under way.
void lb_desk_hold(const LbDesk *d, bool down);
// Orders are taken in turn.
// 0 the line, 1 the outline, 2 the ruler, -1 dark.
void lb_desk_show(const LbDesk *d, int32_t shape);
// The first of these is always tiny and slow, and lb_desk_saw has to follow it.
void lb_desk_turn(const LbDesk *d, uint32_t steps, bool gentle);
void lb_desk_cross(const LbDesk *d);
// 1 it turned a little, 0 nothing, 2 too much.
void lb_desk_saw(const LbDesk *d, uint8_t what);
void lb_desk_finish(const LbDesk *d);

// TURNS THE ROTARY, never fires the laser. Blocks. Only a held button may lead here. Without `turns` there is only light.
bool lb_desk_run(const LbDesk *d, const LbRotary *setup, bool turns, const char *lens, void (*tell)(LbDeskEvent, void *), void *context, char **error);

// Sums. `likely` is 0 if the reading can't tell yet.
bool lb_desk_steps(uint32_t sent, uint32_t turns, double diameter, double *measured, double *off, uint32_t *likely);
bool lb_desk_pivot(double block, double low, double high, double *pivot, double *off);
