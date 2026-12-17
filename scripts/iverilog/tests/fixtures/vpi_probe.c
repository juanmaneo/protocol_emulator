/* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
 * SPDX-License-Identifier: Apache-2.0
 */
#include <vpi_user.h>

static PLI_INT32 probe(PLI_BYTE8 *data)
{
    (void)data;
    vpi_printf("PASS: installed VPI loaded\n");
    return 0;
}

static void register_probe(void)
{
    s_vpi_systf_data task = {0};
    task.type = vpiSysTask;
    task.tfname = "$installed_vpi_probe";
    task.calltf = probe;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = {register_probe, 0};
