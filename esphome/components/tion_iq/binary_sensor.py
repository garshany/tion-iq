import esphome.codegen as cg
from esphome.components import binary_sensor
import esphome.config_validation as cv
from esphome.const import DEVICE_CLASS_PROBLEM, ENTITY_CATEGORY_DIAGNOSTIC

from . import CONF_TION_IQ_ID, TionIqComponent

DEPENDENCIES = ["tion_iq"]

CONF_FILTER_REPLACEMENT = "filter_replacement"
CONF_BIOSAFETY = "biosafety"

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_FILTER_REPLACEMENT): binary_sensor.binary_sensor_schema(
            device_class=DEVICE_CLASS_PROBLEM,
            entity_category=ENTITY_CATEGORY_DIAGNOSTIC,
        ),
        cv.Optional(CONF_BIOSAFETY): binary_sensor.binary_sensor_schema(
            icon="mdi:shield-check",
            entity_category=ENTITY_CATEGORY_DIAGNOSTIC,
        ),
    }
)


async def to_code(config):
    hub = await cg.get_variable(config[CONF_TION_IQ_ID])
    if conf := config.get(CONF_FILTER_REPLACEMENT):
        var = await binary_sensor.new_binary_sensor(conf)
        cg.add(hub.set_filter_replacement_binary_sensor(var))
    if conf := config.get(CONF_BIOSAFETY):
        var = await binary_sensor.new_binary_sensor(conf)
        cg.add(hub.set_biosafety_binary_sensor(var))
