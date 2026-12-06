import esphome.codegen as cg
from esphome.components import number
import esphome.config_validation as cv
from esphome.const import ENTITY_CATEGORY_CONFIG, UNIT_HOUR

from . import CONF_TION_IQ_ID, TionIqComponent, tion_iq_ns

DEPENDENCIES = ["tion_iq"]

CONF_OFF_TIMER = "off_timer"

TionIqOffTimerNumber = tion_iq_ns.class_("TionIqOffTimerNumber", number.Number)

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_OFF_TIMER): number.number_schema(
            TionIqOffTimerNumber,
            entity_category=ENTITY_CATEGORY_CONFIG,
            unit_of_measurement=UNIT_HOUR,
        ),
    }
)


async def to_code(config):
    hub = await cg.get_variable(config[CONF_TION_IQ_ID])
    if conf := config.get(CONF_OFF_TIMER):
        var = await number.new_number(conf, min_value=0.0, max_value=24.0, step=1.0)
        await cg.register_parented(var, config[CONF_TION_IQ_ID])
        cg.add(hub.set_off_timer_number(var))
