import esphome.codegen as cg
from esphome.components import switch
import esphome.config_validation as cv
from esphome.const import ENTITY_CATEGORY_CONFIG

from . import CONF_TION_IQ_ID, TionIqComponent, tion_iq_ns

DEPENDENCIES = ["tion_iq"]

CONF_CHILD_LOCK = "child_lock"

TionIqChildLockSwitch = tion_iq_ns.class_("TionIqChildLockSwitch", switch.Switch)

CONFIG_SCHEMA = cv.Schema(
    {
        cv.GenerateID(CONF_TION_IQ_ID): cv.use_id(TionIqComponent),
        cv.Optional(CONF_CHILD_LOCK): switch.switch_schema(
            TionIqChildLockSwitch,
            entity_category=ENTITY_CATEGORY_CONFIG,
            default_restore_mode="DISABLED",
        ),
    }
)


async def to_code(config):
    hub = await cg.get_variable(config[CONF_TION_IQ_ID])
    if conf := config.get(CONF_CHILD_LOCK):
        var = await switch.new_switch(conf)
        await cg.register_parented(var, config[CONF_TION_IQ_ID])
        cg.add(hub.set_child_lock_switch(var))
