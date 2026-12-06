import esphome.codegen as cg
from esphome.components import select
import esphome.config_validation as cv
from esphome.const import ENTITY_CATEGORY_CONFIG

from . import CONF_TION_IQ_ID, TionIqComponent, tion_iq_ns

DEPENDENCIES = ["tion_iq"]

CONF_LIGHT_SOUND = "light_sound"
LIGHT_SOUND_OPTIONS = ["day", "evening", "night_light", "night"]

TionIqLightSoundSelect = tion_iq_ns.class_("TionIqLightSoundSelect", select.Select)

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_LIGHT_SOUND): select.select_schema(
            TionIqLightSoundSelect,
            entity_category=ENTITY_CATEGORY_CONFIG,
        ),
    }
)


async def to_code(config):
    hub = await cg.get_variable(config[CONF_TION_IQ_ID])
    if conf := config.get(CONF_LIGHT_SOUND):
        var = await select.new_select(conf, options=LIGHT_SOUND_OPTIONS)
        await cg.register_parented(var, config[CONF_TION_IQ_ID])
        cg.add(hub.set_light_sound_select(var))
