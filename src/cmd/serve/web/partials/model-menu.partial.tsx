import { Fragment, h } from "preact";
import { useInject, useReactive } from "../libs/rx.ts";
import { ModelsService } from "../services/models.service.ts";
import { OptionMenu } from "../components/option-menu.tsx";

const capitalize = (text: string) =>
  text.charAt(0).toUpperCase() + text.slice(1);

/** The model menu, and the menu of the selected model's reasoning levels if it has any. */
export function ModelMenu() {
  const models = useReactive(useInject(ModelsService));
  const loaded = models.available.length > 0;

  return (
    <>
      <OptionMenu
        label="Model"
        options={models.available.map((model) => model.name)}
        selected={models.selected}
        error={models.error}
        format={(name) => models.label(name)}
        onSelect={(name) => (models.selected = name)}
      />
      {(!loaded || models.levels.length > 0) && (
        <div className="effort-menu">
          <OptionMenu
            label="Effort"
            options={models.levels}
            selected={models.level}
            error={models.error}
            format={capitalize}
            onSelect={(level) => (models.preferredLevel = level)}
          />
        </div>
      )}
    </>
  );
}
