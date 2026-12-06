import esphome.codegen as cg
from esphome.components import sensor
import esphome.config_validation as cv
from esphome.const import (
    DEVICE_CLASS_DURATION,
    DEVICE_CLASS_PM25,
    DEVICE_CLASS_VOLATILE_ORGANIC_COMPOUNDS,
    ENTITY_CATEGORY_DIAGNOSTIC,
    STATE_CLASS_MEASUREMENT,
    STATE_CLASS_TOTAL_INCREASING,
    UNIT_HOUR,
    UNIT_MICROGRAMS_PER_CUBIC_METER,
    UNIT_PERCENT,
)

from . import CONF_TION_IQ_ID, TionIqComponent

DEPENDENCIES = ["tion_iq"]

CONF_PM25 = "pm25"
CONF_FILTER_DAYS_LEFT = "filter_days_left"
CONF_FILTER_PERCENT = "filter_percent"
CONF_OPERATING_TIME = "operating_time"
CONF_VOC = "voc"

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_PM25): sensor.sensor_schema(
            unit_of_measurement=UNIT_MICROGRAMS_PER_CUBIC_METER,
            accuracy_decimals=0,
            device_class=DEVICE_CLASS_PM25,
            state_class=STATE_CLASS_MEASUREMENT,
        ),
        cv.Optional(CONF_FILTER_DAYS_LEFT): sensor.sensor_schema(
            unit_of_measurement="d",
            accuracy_decimals=0,
            entity_category=ENTITY_CATEGORY_DIAGNOSTIC,
        ),
        cv.Optional(CONF_FILTER_PERCENT): sensor.sensor_schema(
            unit_of_measurement=UNIT_PERCENT,
            accuracy_decimals=0,
            entity_category=ENTITY_CATEGORY_DIAGNOSTIC,
        ),
        cv.Optional(CONF_OPERATING_TIME): sensor.sensor_schema(
            unit_of_measurement=UNIT_HOUR,
            accuracy_decimals=1,
            device_class=DEVICE_CLASS_DURATION,
            state_class=STATE_CLASS_TOTAL_INCREASING,
            entity_category=ENTITY_CATEGORY_DIAGNOSTIC,
        ),
        cv.Optional(CONF_VOC): sensor.sensor_schema(
            accuracy_decimals=0,
            device_class=DEVICE_CLASS_VOLATILE_ORGANIC_COMPOUNDS,
            state_class=STATE_CLASS_MEASUREMENT,
        ),
    }
)


async def to_code(config):
    hub = await cg.get_variable(config[CONF_TION_IQ_ID])

    if pm25_conf := config.get(CONF_PM25):
        sens = await sensor.new_sensor(pm25_conf)
        cg.add(hub.set_pm25_sensor(sens))
    if days_conf := config.get(CONF_FILTER_DAYS_LEFT):
        sens = await sensor.new_sensor(days_conf)
        cg.add(hub.set_filter_days_left_sensor(sens))
    if pct_conf := config.get(CONF_FILTER_PERCENT):
        sens = await sensor.new_sensor(pct_conf)
        cg.add(hub.set_filter_percent_sensor(sens))
    if work_conf := config.get(CONF_OPERATING_TIME):
        sens = await sensor.new_sensor(work_conf)
        cg.add(hub.set_operating_time_sensor(sens))
    if voc_conf := config.get(CONF_VOC):
        sens = await sensor.new_sensor(voc_conf)
        cg.add(hub.set_voc_sensor(sens))
