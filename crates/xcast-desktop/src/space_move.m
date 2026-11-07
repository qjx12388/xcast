#import <Foundation/Foundation.h>
#import <objc/message.h>
#import <objc/runtime.h>
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <mach-o/nlist.h>
#include <string.h>

// shortcut: private SkyLight ABI is verified on macOS 27.2 only; revalidate on OS upgrades.
static void *space_move_symbol(void) {
    const char *path = "/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight";
    const char *name = "__ZL54SLSPerformAsynchronousBridgedWindowManagementOperationP47SLSAsynchronousBridgedWindowManagementOperation";
    if (!dlopen(path, RTLD_LAZY)) return NULL;
    for (uint32_t i = 0; i < _dyld_image_count(); i++) {
        const char *image = _dyld_get_image_name(i);
        if (!image || strcmp(image, path)) continue;
        const struct mach_header_64 *header = (const struct mach_header_64 *)_dyld_get_image_header(i);
        if (!header || header->magic != MH_MAGIC_64) return NULL;
        const uint8_t *start = (const uint8_t *)(header + 1), *end = start + header->sizeofcmds, *cursor = start;
        const struct segment_command_64 *linkedit = NULL;
        const struct symtab_command *symtab = NULL;
        for (uint32_t j = 0; j < header->ncmds; j++) {
            if ((size_t)(end - cursor) < sizeof(struct load_command)) return NULL;
            const struct load_command *cmd = (const struct load_command *)cursor;
            if (cmd->cmdsize < sizeof(*cmd) || cmd->cmdsize > (size_t)(end - cursor)) return NULL;
            if (cmd->cmd == LC_SEGMENT_64 && cmd->cmdsize >= sizeof(struct segment_command_64)) {
                const struct segment_command_64 *segment = (const struct segment_command_64 *)cmd;
                if (!strncmp(segment->segname, SEG_LINKEDIT, sizeof(segment->segname))) linkedit = segment;
            } else if (cmd->cmd == LC_SYMTAB && cmd->cmdsize >= sizeof(struct symtab_command)) {
                symtab = (const struct symtab_command *)cmd;
            }
            cursor += cmd->cmdsize;
        }
        if (!linkedit || !symtab || symtab->symoff < linkedit->fileoff || symtab->stroff < linkedit->fileoff) return NULL;
        uint64_t symoffset = symtab->symoff - linkedit->fileoff, stroffset = symtab->stroff - linkedit->fileoff;
        if (symoffset > linkedit->filesize || stroffset > linkedit->filesize ||
            symtab->nsyms > (linkedit->filesize - symoffset) / sizeof(struct nlist_64) ||
            symtab->strsize > linkedit->filesize - stroffset) return NULL;
        intptr_t slide = _dyld_get_image_vmaddr_slide(i);
        const uint8_t *base = (const uint8_t *)(uintptr_t)(linkedit->vmaddr + slide);
        const struct nlist_64 *symbols = (const struct nlist_64 *)(base + symoffset);
        const char *strings = (const char *)(base + stroffset);
        for (uint32_t j = 0; j < symtab->nsyms; j++) {
            uint32_t offset = symbols[j].n_un.n_strx;
            if (offset >= symtab->strsize) continue;
            const char *candidate = strings + offset;
            if (memchr(candidate, '\0', symtab->strsize - offset) && !strcmp(candidate, name) && symbols[j].n_value)
                return (void *)(uintptr_t)(symbols[j].n_value + slide);
        }
        return NULL;
    }
    return NULL;
}

int xcast_move_window_to_space(uint32_t window, uint64_t space) {
    @autoreleasepool {
        int64_t (*perform)(void *) = space_move_symbol();
        Class cls = objc_getClass("SLSBridgedMoveWindowsToManagedSpaceOperation");
        SEL selector = sel_registerName("initWithWindows:spaceID:");
        if (!perform || !cls || !class_getInstanceMethod(cls, selector)) return 0;
        id operation = ((id (*)(id, SEL, id, uint64_t))objc_msgSend)([cls alloc], selector, @[@(window)], space);
        if (!operation) return 0;
        (void)perform((void *)operation);
        [operation release];
        return 1;
    }
}
