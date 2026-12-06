import esphome.codegen as cg
from esphome.components import text_sensor
import esphome.config_validation as cv
from esphome.const import ENTITY_CATEGORY_DIAGNOSTIC

from . import CONF_TION_IQ_ID, TionIqComponent

DEPENDENCIES = ["tion_iq"]

CONF_AIR_QUALITY = "air_quality"
CONF_FIRMWARE_VERSION = "firmware_version"

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_AIR_QUALITY): text_sensor.text_sensor_schema(),
        cv.Optional(CONF_FIRMWARE_VERSION): text_sensor.text_sensor_schema(
            entity_category=ENTITY_CATEGORY_DIAGNOSTIC,
        ),
    }
)


async def to_code(config):
    hub = await cg.get_variable(config[CONF_TION_IQ_ID])
    if aq_conf := config.get(CONF_AIR_QUALITY):
        var = await text_sensor.new_text_sensor(aq_conf)
        cg.add(hub.set_air_quality_text_sensor(var))
    if fw_conf := config.get(CONF_FIRMWARE_VERSION):
        var = await text_sensor.new_text_sensor(fw_conf)
        cg.add(hub.set_firmware_version_text_sensor(var))
