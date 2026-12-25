import { ISuperTableService } from "@univerjs/engine-formula";
import { UniverSheetsCoreWorkerPreset } from "@univerjs/preset-sheets-core/worker";
import { createUniver, LocaleType } from "@univerjs/presets";
import { Tables } from "./tables";

const presets = [UniverSheetsCoreWorkerPreset()];
const { univer } = createUniver({ locale: LocaleType.EN_US, presets });
univer.__getInjector().replace([ISuperTableService, { useClass: Tables }]);
