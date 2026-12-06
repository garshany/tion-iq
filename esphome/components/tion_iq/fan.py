import esphome.codegen as cg
from esphome.components import fan
import esphome.config_validation as cv

from . import CONF_TION_IQ_ID, TionIqComponent, tion_iq_ns

DEPENDENCIES = ["tion_iq"]

TionIqFan = tion_iq_ns.class_("TionIqFan", fan.Fan, cg.Component)

CONFIG_SCHEMA = fan.fan_schema(TionIqFan).extend(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
    }
)


async def to_code(config):
    var = await fan.new_fan(config)
    await cg.register_component(var, config)
    await cg.register_parented(var, config[CONF_TION_IQ_ID])
