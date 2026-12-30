// All textures of the film: their units, and how they are read. crates/scene/src/film/program.rs has the same names in the same order.
struct texture {
    const char *name;
    GLenum kind, format;
    int levels, repeat, anisotropy, compare;
};
#define ASTC(block, srgb) (((block) == 5 ? 0x93B2 : (block) == 6 ? 0x93B4 : 0x93B7) + ((srgb) ? 0x20 : 0))
static const struct texture textures[] = {
    {"baked", GL_TEXTURE_2D, ASTC(6, 1), 1, 0, 2, 0}, {"baked_night", GL_TEXTURE_2D, ASTC(6, 1), 1, 0, 1, 0}, {"fine", GL_TEXTURE_2D, ASTC(6, 1), 1, 0, 2, 0}, {"fine_night", GL_TEXTURE_2D, ASTC(8, 1), 1, 0, 1, 0}, {"facing", GL_TEXTURE_2D, ASTC(6, 0), 1, 0, 1, 0},
    {"mask", GL_TEXTURE_2D, ASTC(6, 0), 1, 0, 1, 0}, {"near0", GL_TEXTURE_2D, ASTC(5, 0), 1, 1, 1, 0}, {"near1", GL_TEXTURE_2D, ASTC(5, 0), 1, 1, 1, 0},
    {"near2", GL_TEXTURE_2D, ASTC(5, 0), 1, 1, 1, 0}, {"near3", GL_TEXTURE_2D, ASTC(5, 0), 1, 1, 1, 0}, {"atlas", GL_TEXTURE_2D, ASTC(6, 1), 1, 0, 1, 0},
    {"glow", GL_TEXTURE_2D, ASTC(6, 0), 1, 1, 1, 0}, {"ship_colour", GL_TEXTURE_2D, ASTC(6, 1), 1, 1, 2, 0}, {"ship_bump", GL_TEXTURE_2D, ASTC(5, 0), 1, 1, 2, 0}, {"ship_stuff", GL_TEXTURE_2D, ASTC(6, 0), 1, 1, 2, 0},
    {"ship_glow", GL_TEXTURE_2D, ASTC(8, 1), 1, 1, 2, 0}, {"noise", GL_TEXTURE_2D, GL_R8, 1, 1, 1, 0}, {"waves", GL_TEXTURE_2D, GL_RG8, 1, 1, 2, 0},
    {"around", GL_TEXTURE_CUBE_MAP, GL_RGBA16F, 1, 0, 1, 0}, {"table", GL_TEXTURE_2D, GL_RGBA16F, 0, 0, 1, 0}, {"words", GL_TEXTURE_2D, GL_R8, 1, 0, 1, 0},
    {"towns", GL_TEXTURE_2D, GL_RG8, 1, 0, 2, 0},
    // Drawn for each picture.
    {"near_shadow", GL_TEXTURE_2D, GL_DEPTH_COMPONENT16, 0, 0, 1, 1}, {"far_shadow", GL_TEXTURE_2D, GL_DEPTH_COMPONENT16, 0, 0, 1, 1},
    {"mirrored", GL_TEXTURE_2D, GL_R11F_G11F_B10F, 0, 0, 1, 0}, {"scene", GL_TEXTURE_2D, GL_RGBA16F, 0, 0, 1, 0}, {"soft", GL_TEXTURE_2D, GL_RGBA16F, 0, 0, 1, 0},
    {"bloom", GL_TEXTURE_2D, GL_R11F_G11F_B10F, 0, 0, 1, 0}, {"streaks", GL_TEXTURE_2D, GL_R11F_G11F_B10F, 0, 0, 1, 0},
};
enum { TEXTURES = sizeof textures / sizeof *textures };

static void settings(const struct texture *t) {
    glTexParameteri(t->kind, GL_TEXTURE_MIN_FILTER, t->levels ? GL_LINEAR_MIPMAP_LINEAR : GL_LINEAR);
    glTexParameteri(t->kind, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glTexParameteri(t->kind, GL_TEXTURE_WRAP_S, t->repeat ? GL_REPEAT : GL_CLAMP_TO_EDGE);
    glTexParameteri(t->kind, GL_TEXTURE_WRAP_T, t->repeat ? GL_REPEAT : GL_CLAMP_TO_EDGE);
    if (t->anisotropy > 1) glTexParameterf(t->kind, GL_TEXTURE_MAX_ANISOTROPY_EXT, t->anisotropy);
    if (t->compare) glTexParameteri(t->kind, GL_TEXTURE_COMPARE_MODE, GL_COMPARE_REF_TO_TEXTURE), glTexParameteri(t->kind, GL_TEXTURE_COMPARE_FUNC, GL_LEQUAL);
}

// Bytes of an attribute.
static int attribute(int at, char letter, int stride, int offset) {
    void *o = (void *)(size_t)offset;
    glEnableVertexAttribArray(at);
    switch (letter) {
    case '2': case '3': case '4': glVertexAttribPointer(at, letter - '0', GL_FLOAT, 0, stride, o); return (letter - '0') * 4;
    case 'n': glVertexAttribPointer(at, 4, GL_INT_2_10_10_10_REV, 1, stride, o); return 4;
    case 'w': glVertexAttribPointer(at, 2, GL_UNSIGNED_SHORT, 1, stride, o); return 4;
    case 's': case 'S': glVertexAttribPointer(at, 4, GL_SHORT, letter == 'S', stride, o); return 8;
    case 'b': case 'u': glVertexAttribPointer(at, 4, GL_UNSIGNED_BYTE, letter == 'u', stride, o); return 4;
    case '.': glDisableVertexAttribArray(at); return 4;
    }
    exit(3);
}
