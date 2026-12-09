import esphome.codegen as cg
from esphome.components import button
import esphome.config_validation as cv
from esphome.const import ENTITY_CATEGORY_CONFIG

from . import CONF_TION_IQ_ID, TionIqComponent, tion_iq_ns

DEPENDENCIES = ["tion_iq"]

CONF_RESET_FILTER = "reset_filter"

TionIqResetFilterButton = tion_iq_ns.class_("TionIqResetFilterButton", button.Button)

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_RESET_FILTER): button.button_schema(
            TionIqResetFilterButton,
            icon="mdi:air-filter",
            entity_category=ENTITY_CATEGORY_CONFIG,
        ),
    }
)


async def to_code(config):
    if conf := config.get(CONF_RESET_FILTER):
        var = await button.new_button(conf)
        await cg.register_parented(var, config[CONF_TION_IQ_ID])
