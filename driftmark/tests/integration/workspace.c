#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wayland-client.h>
#include "ext-workspace-v1-client-protocol.h"

struct workspace {
    struct ext_workspace_handle_v1 *handle;
    char *name;
    struct workspace *next;
};

static struct ext_workspace_manager_v1 *manager;
static struct workspace *workspaces;
static int listed;

static void handle_id(void *data, struct ext_workspace_handle_v1 *handle, const char *id) {
    (void)data, (void)handle, (void)id;
}

static void handle_name(void *data, struct ext_workspace_handle_v1 *handle, const char *name) {
    (void)handle;
    struct workspace *workspace = data;
    free(workspace->name);
    workspace->name = strdup(name);
}

static void handle_coordinates(void *data, struct ext_workspace_handle_v1 *handle, struct wl_array *coordinates) {
    (void)data, (void)handle, (void)coordinates;
}

static void handle_state(void *data, struct ext_workspace_handle_v1 *handle, uint32_t state) {
    (void)data, (void)handle, (void)state;
}

static void handle_capabilities(void *data, struct ext_workspace_handle_v1 *handle, uint32_t capabilities) {
    (void)data, (void)handle, (void)capabilities;
}

static void handle_removed(void *data, struct ext_workspace_handle_v1 *handle) {
    (void)handle;
    struct workspace *workspace = data;
    free(workspace->name);
    workspace->name = NULL;
}

static const struct ext_workspace_handle_v1_listener handle_listener = {
    .id = handle_id,
    .name = handle_name,
    .coordinates = handle_coordinates,
    .state = handle_state,
    .capabilities = handle_capabilities,
    .removed = handle_removed,
};

static void manager_group(void *data, struct ext_workspace_manager_v1 *m, struct ext_workspace_group_handle_v1 *group) {
    (void)data, (void)m, (void)group;
}

static void manager_workspace(void *data, struct ext_workspace_manager_v1 *m, struct ext_workspace_handle_v1 *handle) {
    (void)data, (void)m;
    struct workspace *workspace = calloc(1, sizeof *workspace);
    workspace->handle = handle;
    workspace->next = workspaces;
    workspaces = workspace;
    ext_workspace_handle_v1_add_listener(handle, &handle_listener, workspace);
}

static void manager_done(void *data, struct ext_workspace_manager_v1 *m) {
    (void)data, (void)m;
    listed = 1;
}

static void manager_finished(void *data, struct ext_workspace_manager_v1 *m) {
    (void)data, (void)m;
}

static const struct ext_workspace_manager_v1_listener manager_listener = {
    .workspace_group = manager_group,
    .workspace = manager_workspace,
    .done = manager_done,
    .finished = manager_finished,
};

static void global(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    (void)data, (void)version;
    if (strcmp(interface, ext_workspace_manager_v1_interface.name) == 0) {
        manager = wl_registry_bind(registry, name, &ext_workspace_manager_v1_interface, 1);
        ext_workspace_manager_v1_add_listener(manager, &manager_listener, NULL);
    }
}

static void global_remove(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data, (void)registry, (void)name;
}

static const struct wl_registry_listener registry_listener = {
    .global = global,
    .global_remove = global_remove,
};

int main(int argc, char **argv) {
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) {
        fprintf(stderr, "workspace: no wayland display\n");
        return 2;
    }
    struct wl_registry *registry = wl_display_get_registry(display);
    wl_registry_add_listener(registry, &registry_listener, NULL);
    wl_display_roundtrip(display);
    if (!manager) {
        fprintf(stderr, "workspace: the compositor has no ext-workspace-v1\n");
        return 2;
    }
    while (!listed) {
        if (wl_display_dispatch(display) < 0) {
            return 2;
        }
    }
    int found = 0;
    for (struct workspace *workspace = workspaces; workspace; workspace = workspace->next) {
        if (!workspace->name) {
            continue;
        }
        puts(workspace->name);
        if (argc > 1 && strcmp(workspace->name, argv[1]) == 0) {
            ext_workspace_handle_v1_activate(workspace->handle);
            found = 1;
        }
    }
    if (argc > 1) {
        if (!found) {
            fprintf(stderr, "workspace: there is no workspace '%s'\n", argv[1]);
            return 1;
        }
        ext_workspace_manager_v1_commit(manager);
        wl_display_roundtrip(display);
    }
    return 0;
}
